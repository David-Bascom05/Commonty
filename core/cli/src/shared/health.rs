//! Is this box healthy, as far as its OS goes. Services are not asked: one
//! that breaks raises an alert, it does not roll the OS back.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Without these a box cannot be repaired, trusted or sent another release.
/// Anything else may fail without the release being undone
const NEEDED: [&str; 5] = [
    "sshd.service",
    "local-fs.target",
    "nix-daemon.socket",
    "commonty-disk-check.service",
    "commonty-update.timer",
];

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Network {
    Reached,
    /// nothing could be fetched before the switch either, so the release is
    /// not to blame for it
    Unreached,
}

/// The way in from outside (os/base/access/tunnel.nix): its unit, and the
/// address that answers once it is connected
pub const TUNNEL: &str = "commonty-tunnel.service";

/// How the box was just before the release
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Before {
    pub failed: Vec<String>,
    pub network: Network,
    /// whether the tunnel was connected. None: the box has no tunnel, or the
    /// trial began on an older agent
    #[serde(default)]
    pub tunnel: Option<bool>,
}

/// Whether the tunnel says it is connected, at `ready` (its /ready address)
pub fn tunnel_ready(ready: &str) -> bool {
    Command::new("curl")
        .args([
            "--silent",
            "--fail",
            "--max-time",
            "5",
            "--output",
            "/dev/null",
        ])
        .arg(ready)
        .status()
        .is_ok_and(|s| s.success())
}

pub fn failed_units() -> Result<Vec<String>> {
    let out = Command::new("systemctl")
        .args(["list-units", "--state=failed", "--plain", "--no-legend"])
        .output()
        .context("listing failed units")?;
    Ok(String::from_utf8(out.stdout)?
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(String::from)
        .collect())
}

/// Units that have failed since just before the release: worth telling the
/// admin, not worth going back for
pub fn newly_failed(before: &Before) -> Result<Vec<String>> {
    Ok(failed_units()?
        .into_iter()
        .filter(|u| !before.failed.contains(u))
        .collect())
}

/// `reaches` says whether a release can be fetched now; `tunnel`, where the
/// box has one, whether it is connected
pub fn check(
    before: &Before,
    created: u64,
    reaches: impl Fn() -> bool,
    tunnel: Option<&dyn Fn() -> bool>,
) -> Result<()> {
    let needed = NEEDED
        .iter()
        .copied()
        .chain(tunnel.is_some().then_some(TUNNEL));
    for unit in needed {
        let active = Command::new("systemctl")
            .args(["is-active", "--quiet", unit])
            .status()?;
        if !active.success() {
            bail!("{unit} is not running");
        }
    }
    let pools = Command::new("zpool").args(["status", "-x"]).output()?;
    let pools = String::from_utf8(pools.stdout)?;
    if pools.trim() != "all pools are healthy" {
        bail!("a pool is not healthy");
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    if now + 300 < created {
        bail!("the clock is behind the release");
    }
    if before.network == Network::Reached && !reaches() {
        bail!("no release can be fetched any more");
    }
    // a network check, so it counts only if it passed before the switch
    if let Some(connected) = tunnel {
        if before.tunnel == Some(true) && !connected() {
            bail!("the tunnel no longer connects");
        }
    }
    Ok(())
}

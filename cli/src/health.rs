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

/// How the box was just before the release
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Before {
    pub failed: Vec<String>,
    pub network: Network,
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

/// `reaches` says whether a release can be fetched now
pub fn check(before: &Before, created: u64, reaches: impl Fn() -> bool) -> Result<()> {
    for unit in NEEDED {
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
    Ok(())
}

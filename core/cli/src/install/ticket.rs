//! The tickets this machine has written sticks with (nix/installer/proof.nix)
use crate::install::lan;
use anyhow::{Context, Result};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A stick installs for this long after it was written
const LASTS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn dir() -> Result<PathBuf> {
    let config = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").context("no HOME")?).join(".config"),
    };
    Ok(config.join("commonty").join("tickets"))
}

/// A new ticket, kept, as the text the stick carries
pub fn make() -> Result<String> {
    let mut bytes = [0u8; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let dir = dir()?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(format!("{at}.ticket")))?
        .write_all(text.as_bytes())?;
    Ok(text)
}

/// The tickets still good
pub fn good() -> Result<Vec<Vec<u8>>> {
    let dir = dir()?;
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(out);
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "ticket") {
            continue;
        }
        let age = fs::metadata(&path)?
            .modified()?
            .elapsed()
            .unwrap_or_default();
        if age <= LASTS {
            out.extend(lan::unhex(fs::read_to_string(&path)?.trim()));
        }
    }
    Ok(out)
}

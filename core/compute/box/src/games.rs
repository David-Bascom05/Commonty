// The files kept for a game server beside its disks (written by
// commonty-games-box), so that a wipe takes them too
use std::fs;

/// the server's settings, beside its disks
pub const SETTINGS: &str = "game.json";
/// the newest backup, taken out when it went to sleep, and what it is
pub const ASLEEP_COPY: &str = "asleep.zip";
pub const ASLEEP_META: &str = "asleep.json";
/// every file the box keeps for a game server beside its disks
pub const FILES: [&str; 4] = [SETTINGS, ASLEEP_COPY, "asleep.zip.part", ASLEEP_META];

/// The copy taken out at the last power off, gone
pub fn forget_copy(disks: &std::path::Path) {
    let _ = fs::remove_file(disks.join(ASLEEP_META));
    let _ = fs::remove_file(disks.join(ASLEEP_COPY));
}

/// Every file the box keeps for a game server, gone (a wipe, another OS)
pub fn forget(disks: &std::path::Path) -> Result<(), String> {
    for f in FILES {
        match fs::remove_file(disks.join(f)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{f}: {e}")),
        }
    }
    Ok(())
}

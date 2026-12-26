// The files kept for a game server beside its disks (written by
// commonty-games-box), so that a wipe takes them too
use std::fs;

/// the server's settings, beside its disks
pub const SETTINGS: &str = "game.json";
/// the newest backup, taken out when it went to sleep, and what it is
pub const ASLEEP_COPY: &str = "asleep.zip";
pub const ASLEEP_META: &str = "asleep.json";
/// its planned stops, and how far they are
pub const PLAN: &str = "plan.json";
/// every file the box keeps for a game server beside its disks
pub const FILES: [&str; 5] = [SETTINGS, ASLEEP_COPY, "asleep.zip.part", ASLEEP_META, PLAN];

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

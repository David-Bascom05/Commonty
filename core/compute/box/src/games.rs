// The files kept for a game server beside its disks (written by
// commonty-games-box), so that a wipe takes them too
use std::fs;

/// the server's settings, beside its disks
pub const SETTINGS: &str = "game.json";
/// the newest backup, taken out when it went to sleep, and what it is
pub const ASLEEP_COPY: &str = "asleep.zip";
pub const ASLEEP_META: &str = "asleep.json";
/// every file the box keeps for a game server beside its disks
pub const FILES: [&str; 5] = [SETTINGS, ASLEEP_COPY, "asleep.zip.part", ASLEEP_META, ARRIVED];
/// that a server arriving from another box has read its whole world back
/// (commonty-games-box writes it)
pub const ARRIVED: &str = "arrived.json";

/// Whether the copy beside the disks is the world as the server's last stop
/// left it: made with the game stopped, and nothing run since
pub fn world_out(disks: &std::path::Path) -> Result<bool, String> {
    copy_is(disks, |m| m["final"] == true)
}

/// Whether that copy is all a move takes along: a stop leaves the mods out of
/// one too large with them, which a move does not do
pub fn all_out(disks: &std::path::Path) -> Result<bool, String> {
    copy_is(disks, |m| m["final"] == true && m["without_mods"] != true)
}

fn copy_is(disks: &std::path::Path, good: impl Fn(&serde_json::Value) -> bool) -> Result<bool, String> {
    let meta = commonty_storage::kept::read(&disks.join(ASLEEP_META)).map_err(|e| format!("{ASLEEP_META}: {e}"))?;
    let is = meta.and_then(|b| serde_json::from_slice(&b).ok()).is_some_and(|m| good(&m));
    Ok(is && disks.join(ASLEEP_COPY).is_file())
}

/// The copy gone, before the world may change
pub fn forget_copy(disks: &std::path::Path) -> Result<(), String> {
    for f in [ASLEEP_META, ASLEEP_COPY] {
        match fs::remove_file(disks.join(f)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{f}: {e}")),
            _ => {}
        }
    }
    Ok(())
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

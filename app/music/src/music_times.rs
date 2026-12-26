//! How long the person waited for sound, in this device's `music.log`: a
//! line per press and per jump, the milliseconds and nothing else (no
//! title, no artist, no address, no time of day). It never leaves the device
use commonty_music_play::{Heard, Player};
use std::path::Path;

/// The file begins again past this
const MOST: u64 = 64 << 10;

/// Write down the waits that ended since the last look
pub(crate) fn note(dir: &Path, player: &Player) {
    let heard = player.heard();
    if !heard.is_empty() { write(dir, &heard); }
}

// a log that cannot be written stops no music
fn write(dir: &Path, heard: &[Heard]) {
    use std::io::Write;
    let path = dir.join("music.log");
    let full = std::fs::metadata(&path).is_ok_and(|m| m.len() > MOST);
    let lines: String = heard.iter().map(|h| format!("{} {} ms\n", if h.jump { "jump" } else { "press" }, h.ms)).collect();
    let file = std::fs::OpenOptions::new().create(true).append(!full).write(true).truncate(full).open(path);
    if let Ok(mut f) = file { let _ = f.write_all(lines.as_bytes()); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_holds_a_line_per_wait_and_begins_again_when_full() {
        let d = tempfile::tempdir().unwrap();
        let read = || std::fs::read_to_string(d.path().join("music.log")).unwrap();
        write(d.path(), &[Heard { jump: false, ms: 412 }]);
        write(d.path(), &[Heard { jump: true, ms: 38 }, Heard { jump: false, ms: 2 }]);
        assert_eq!(read(), "press 412 ms\njump 38 ms\npress 2 ms\n");
        std::fs::write(d.path().join("music.log"), vec![b'x'; MOST as usize + 1]).unwrap();
        write(d.path(), &[Heard { jump: true, ms: 7 }]);
        assert_eq!(read(), "jump 7 ms\n");
        // no folder to write in: nothing happens
        write(&d.path().join("gone"), &[Heard { jump: true, ms: 7 }]);
    }
}

//! When this box restarts itself for a release: said ahead, so that what runs
//! on it can warn the people using it (docs/design/os.md, Update order and
//! reboots; games.md, a planned stop). The time is in a file others read, in
//! Unix seconds and nothing else
use crate::update;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Said at least this long ahead, in seconds
pub const NOTICE: u64 = 30 * 60;
/// The window is still open this long after the time said: the updater looks
/// every few minutes, not at the second
const SPARE: u64 = 10 * 60;
/// A time missed by more is not what anyone was told: it is said again
const LATE: u64 = 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said {
    pub at: u64,
    /// the admin asked for it, or it is a release taken back: no window
    pub asked: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Due {
    Now,
    /// said already, and still ahead
    Wait(Said),
    /// to be said
    Say(Said),
}

/// Whether to restart now, and else when. `open`: whether the window is open
/// at a time
pub fn due(
    now: u64,
    notice: u64,
    asked: bool,
    said: Option<Said>,
    open: impl Fn(u64) -> Result<bool>,
) -> Result<Due> {
    if let Some(s) = said {
        if now < s.at {
            // asked for since: never later than that
            if !(asked && s.at > now + notice) {
                return Ok(Due::Wait(s));
            }
        } else if now - s.at < LATE && (asked || s.asked || open(now)?) {
            return Ok(Due::Now);
        }
    }
    let mut at = now + notice;
    if !asked {
        // then every quarter of an hour, as windows open on one in every zone
        let end = at + 26 * 3600;
        while !(open(at)? && (notice == 0 || open(at + SPARE)?)) {
            at = (at / 900 + 1) * 900;
            if at > end {
                bail!("the restart window never opens");
            }
        }
    }
    Ok(if at <= now {
        Due::Now
    } else {
        Due::Say(Said { at, asked })
    })
}

/// Where the time is said: /run, so a restart clears it
pub struct Board {
    at: PathBuf,
    /// the same time again, when it was asked for: the updater's own
    asked: PathBuf,
}

impl Board {
    pub fn new(run: &Path) -> Board {
        Board {
            at: run.join("commonty-restart-at"),
            asked: run.join("commonty-restart-asked"),
        }
    }

    pub fn read(&self) -> Result<Option<Said>> {
        let time = |p: &Path| -> Result<Option<u64>> {
            match fs::read_to_string(p) {
                // one that is no time is said afresh
                Ok(t) => Ok(t.trim().parse().ok()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e).with_context(|| p.display().to_string()),
            }
        };
        let Some(at) = time(&self.at)? else {
            return Ok(None);
        };
        let asked = time(&self.asked)? == Some(at);
        Ok(Some(Said { at, asked }))
    }

    pub fn say(&self, s: Said) -> Result<()> {
        if s.asked {
            put(&self.asked, s.at)?;
        }
        put(&self.at, s.at)
    }

    /// No restart is coming any more
    pub fn unsay(&self) -> Result<()> {
        for p in [&self.at, &self.asked] {
            match fs::remove_file(p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(e).with_context(|| p.display().to_string())
                }
                _ => {}
            }
        }
        Ok(())
    }
}

// whole or not at all: others read it at any moment
fn put(p: &Path, at: u64) -> Result<()> {
    let new = p.with_extension("new");
    fs::write(&new, format!("{at}\n")).with_context(|| new.display().to_string())?;
    fs::rename(&new, p).with_context(|| p.display().to_string())
}

/// Whether `window` (3-5; none is always open) is open at `t`, by the clock of
/// the zone TZ names, summer time and all
pub fn open_at(window: Option<&str>, t: u64) -> Result<bool> {
    let Some(window) = window else {
        return Ok(true);
    };
    let hour = clock(t, "%H")?.parse().context("date's hour")?;
    update::within(window, hour)
}

/// `t` as the box's own clock writes it
pub fn clock(t: u64, format: &str) -> Result<String> {
    let out = Command::new("date")
        .arg(format!("--date=@{t}"))
        .arg(format!("+{format}"))
        .output()
        .context("running date")?;
    if !out.status.success() {
        bail!("date failed ({})", out.status);
    }
    Ok(String::from_utf8(out.stdout)?.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;
    const H: u64 = 3600;

    // 3 to 5 every day
    fn night(t: u64) -> Result<bool> {
        update::within("3-5", t % DAY / H)
    }

    fn say(at: u64, asked: bool) -> Due {
        Due::Say(Said { at, asked })
    }

    #[test]
    fn said_half_an_hour_ahead_and_inside_the_window() {
        let at = |now| due(now, NOTICE, false, None, night).unwrap();
        // by day: as the next window opens
        assert_eq!(at(DAY + 12 * H), say(2 * DAY + 3 * H, false));
        // just before it opens: half an hour is kept
        assert_eq!(at(DAY + 2 * H + 50 * 60), say(DAY + 3 * H + 20 * 60, false));
        // inside, with room
        assert_eq!(at(DAY + 4 * H), say(DAY + 4 * H + 1800, false));
        // too late for this one: tomorrow's
        assert_eq!(at(DAY + 4 * H + 25 * 60), say(2 * DAY + 3 * H, false));
        // every time of a day gives one in the window, half an hour ahead or more
        for now in (DAY..2 * DAY).step_by(61) {
            let Due::Say(s) = at(now) else { panic!("at {now}") };
            assert!(s.at >= now + NOTICE && night(s.at).unwrap() && night(s.at + SPARE).unwrap(), "{now} {s:?}");
        }
    }

    #[test]
    fn not_before_the_time_said_and_not_long_after() {
        let s = Said { at: DAY + 3 * H, asked: false };
        let at = |now| due(now, NOTICE, false, Some(s), night).unwrap();
        assert_eq!(at(s.at - 1), Due::Wait(s));
        assert_eq!(at(s.at), Due::Now);
        assert_eq!(at(s.at + 6 * 60), Due::Now);
        // missed (held up by something else): said again, half an hour ahead
        assert_eq!(at(s.at + LATE), say(s.at + LATE + NOTICE, false));
        // the window closed meanwhile
        let late = Said { at: DAY + 4 * H + 50 * 60, asked: false };
        assert_eq!(due(DAY + 5 * H, NOTICE, false, Some(late), night).unwrap(), say(2 * DAY + 3 * H, false));
    }

    #[test]
    fn asked_for_it_is_half_an_hour_whatever_the_window() {
        let noon = DAY + 12 * H;
        assert_eq!(due(noon, NOTICE, true, None, night).unwrap(), say(noon + NOTICE, true));
        // sooner than tonight's
        let tonight = Said { at: 2 * DAY + 3 * H, asked: false };
        assert_eq!(due(noon, NOTICE, true, Some(tonight), night).unwrap(), say(noon + NOTICE, true));
        // asked again: the time players were told stays
        let s = Said { at: noon + NOTICE, asked: true };
        assert_eq!(due(noon + 60, NOTICE, true, Some(s), night).unwrap(), Due::Wait(s));
        // the timer's own look carries it out, outside the window
        assert_eq!(due(noon + 60, NOTICE, false, Some(s), night).unwrap(), Due::Wait(s));
        assert_eq!(due(s.at, NOTICE, false, Some(s), night).unwrap(), Due::Now);
    }

    #[test]
    fn a_window_that_never_opens_is_said() {
        assert!(due(DAY, NOTICE, false, None, |_| Ok(false)).is_err());
        assert_eq!(due(DAY, 0, false, None, |_| Ok(true)).unwrap(), Due::Now);
    }

    #[test]
    fn the_board_holds_a_plain_time() {
        let d = tempfile::tempdir().unwrap();
        let b = Board::new(d.path());
        assert_eq!(b.read().unwrap(), None);
        let s = Said { at: 1_800_000_000, asked: true };
        b.say(s).unwrap();
        assert_eq!(fs::read_to_string(d.path().join("commonty-restart-at")).unwrap(), "1800000000\n");
        assert_eq!(b.read().unwrap(), Some(s));
        // a later one of the window's is not taken for one asked for
        let t = Said { at: 1_800_003_600, asked: false };
        b.say(t).unwrap();
        assert_eq!(b.read().unwrap(), Some(t));
        b.unsay().unwrap();
        b.unsay().unwrap();
        assert_eq!(b.read().unwrap(), None);
    }

    #[test]
    fn the_clock_is_the_boxs_own() {
        assert!(open_at(None, 0).unwrap());
        let hour: u64 = clock(1_800_000_000, "%H").unwrap().parse().unwrap();
        assert!(open_at(Some(&format!("{hour}-{}", hour + 1)), 1_800_000_000).unwrap());
        assert!(open_at(Some("x"), 0).is_err());
    }
}

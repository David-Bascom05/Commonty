//! Which of a server's processes are the game, and asking them to end: the
//! game alone, not what runs it or reads its output.
pub use commonty_games_core::start::shell_ends_it;
use commonty_games_core::start::HELPERS;
use std::collections::{HashMap, HashSet};

const SHELLS: [&str; 3] = ["bash", "sh", "dash"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Game,
    Shell,
    Helper,
}

pub struct Proc {
    pub pid: i32,
    pub kind: Kind,
}

/// A process's name, state, parent and group, from its `stat`
fn stat(line: &str) -> Option<(&str, &str, i32, i32)> {
    let (open, close) = (line.find('(')?, line.rfind(')')?);
    let mut rest = line.get(close + 1..)?.split_whitespace();
    Some((line.get(open + 1..close)?, rest.next()?, rest.next()?.parse().ok()?, rest.next()?.parse().ok()?))
}

/// What lives of the group, and whatever its processes started in others.
/// Dead ones nobody has waited for yet are gone
pub fn of(group: i32) -> Vec<Proc> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return vec![] };
    let mut all = HashMap::new();
    for pid in dir.flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()) {
        let Ok(line) = std::fs::read(format!("/proc/{pid}/stat")) else { continue };
        if let Some((name, state, parent, of)) = stat(&String::from_utf8_lossy(&line)) {
            all.insert(pid, (name.to_string(), matches!(state, "Z" | "X"), parent, of));
        }
    }
    let mut ours: HashSet<i32> = all.iter().filter(|(_, p)| p.3 == group).map(|(pid, _)| *pid).collect();
    loop {
        let more: Vec<i32> = all.iter().filter(|(pid, p)| !ours.contains(pid) && ours.contains(&p.2)).map(|(pid, _)| *pid).collect();
        if more.is_empty() {
            break;
        }
        ours.extend(more);
    }
    let kind = |name: &str| match name {
        n if SHELLS.contains(&n) => Kind::Shell,
        n if HELPERS.contains(&n) => Kind::Helper,
        _ => Kind::Game,
    };
    ours.iter().filter_map(|pid| all.get(pid).map(|p| (pid, p))).filter(|(_, p)| !p.1).map(|(pid, p)| Proc { pid: *pid, kind: kind(&p.0) }).collect()
}

/// Whether the game itself still runs
pub fn plays(group: i32) -> bool {
    of(group).iter().any(|p| p.kind == Kind::Game)
}

/// The signals a process has a hand for, as its `status` says
fn catches(status: &str, sig: i32) -> bool {
    let set = status.lines().find_map(|l| l.strip_prefix("SigCgt:")).and_then(|s| u64::from_str_radix(s.trim(), 16).ok());
    set.is_some_and(|s| s & (1 << (sig - 1)) != 0)
}

/// The game asked to end. `shell`: its start line's own shell is, which then
/// ends the game. False if nothing of it has a hand for being asked, so it
/// just ends, unsaved
pub fn ask(group: i32, shell: bool) -> bool {
    let all = of(group);
    let of_kind = |k: Kind| all.iter().filter(move |p| p.kind == k).map(|p| p.pid);
    let mut to: Vec<i32> = if shell { vec![] } else { of_kind(Kind::Game).collect() };
    if to.is_empty() {
        to = of_kind(Kind::Shell).collect();
    }
    let mut heard = false;
    for pid in to {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        // one started in the background has the interrupt off, unless it
        // took it itself
        let sig = if !catches(&status, libc::SIGINT) && catches(&status, libc::SIGTERM) { libc::SIGTERM } else { libc::SIGINT };
        heard |= catches(&status, sig);
        unsafe { libc::kill(pid, sig) };
    }
    heard
}

/// All that is left of it, sent `sig`
pub fn send(group: i32, sig: i32) {
    for p in of(group) {
        if sig == libc::SIGKILL || p.kind != Kind::Helper {
            unsafe { libc::kill(p.pid, sig) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_proc_says() {
        assert_eq!(stat("12 (a) b (c) S 1 9 9 0"), Some(("a) b (c", "S", 1, 9)));
        assert_eq!(stat("12 (a"), None);
        let status = "Name:\tx\nSigIgn:\t0000000000000002\nSigCgt:\t0000000000004000\n";
        assert!(catches(status, libc::SIGTERM) && !catches(status, libc::SIGINT));
    }
}

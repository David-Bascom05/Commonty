//! The game's output, as it comes: kept in memory for the live console (the
//! last lines, each numbered so a reader asks only for what is new), and
//! appended to the log file, which turns over at a size.
use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const KEEP: usize = 2000;
const LINE_MAX: usize = 4096;
pub const LOG_MAX: u64 = 8 << 20;

#[derive(Default)]
struct Inner {
    lines: VecDeque<(u64, String)>,
    next: u64,
    log: Option<(PathBuf, std::fs::File)>,
}

#[derive(Clone, Default)]
pub struct Console {
    inner: Arc<(Mutex<Inner>, Condvar)>,
}

impl Console {
    pub fn with_log(path: PathBuf) -> std::io::Result<Console> {
        let f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
        let c = Console::default();
        c.inner.0.lock().unwrap().log = Some((path, f));
        Ok(c)
    }

    pub fn push(&self, line: &str) {
        // a game's bytes are not ours to vouch for: control characters but tab go
        let mut clean: String = line.chars().filter(|c| !c.is_control() || *c == '\t').collect();
        if clean.len() > LINE_MAX {
            let mut cut = LINE_MAX;
            while !clean.is_char_boundary(cut) {
                cut -= 1;
            }
            clean.truncate(cut);
        }
        let (m, cv) = &*self.inner;
        let mut i = m.lock().unwrap();
        let n = i.next;
        i.next += 1;
        if let Some((path, f)) = i.log.as_mut() {
            if f.metadata().map(|m| m.len()).unwrap_or(0) > LOG_MAX {
                let old = path.with_extension("log.1");
                let _ = std::fs::rename(&*path, old);
                if let Ok(nf) = std::fs::OpenOptions::new().create(true).append(true).open(&*path) {
                    *f = nf;
                }
            }
            let _ = writeln!(f, "{clean}");
        }
        i.lines.push_back((n, clean));
        while i.lines.len() > KEEP {
            i.lines.pop_front();
        }
        cv.notify_all();
    }

    /// Lines numbered `after` and later, and the number to ask from next.
    pub fn since(&self, after: u64) -> (Vec<(u64, String)>, u64) {
        let i = self.inner.0.lock().unwrap();
        (i.lines.iter().filter(|(n, _)| *n >= after).cloned().collect(), i.next)
    }

    pub fn next(&self) -> u64 {
        self.inner.0.lock().unwrap().next
    }

    /// Wait until a line from `after` on holds `needle`, or the time is up.
    pub fn wait_for(&self, after: u64, needle: &str, timeout: Duration) -> bool {
        let (m, cv) = &*self.inner;
        let deadline = std::time::Instant::now() + timeout;
        let mut i = m.lock().unwrap();
        loop {
            if i.lines.iter().any(|(n, l)| *n >= after && l.contains(needle)) {
                return true;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            i = cv.wait_timeout(i, deadline - now).unwrap().0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_lines_and_turnover() {
        let dir = tempfile::tempdir().unwrap();
        let c = Console::with_log(dir.path().join("game.log")).unwrap();
        c.push("one\x1b[31m");
        c.push("two");
        let (l, next) = c.since(1);
        assert_eq!(l, vec![(1, "two".to_string())]);
        assert_eq!(next, 2);
        assert_eq!(c.since(0).0[0].1, "one[31m");
        for i in 0..KEEP + 5 {
            c.push(&i.to_string());
        }
        assert_eq!(c.since(0).0.len(), KEEP);
        assert!(c.wait_for(0, "7", Duration::from_millis(1)));
        assert!(!c.wait_for(c.next(), "7", Duration::from_millis(10)));
        let big = "x".repeat(LINE_MAX * 2);
        c.push(&big);
        assert_eq!(c.since(c.next() - 1).0[0].1.len(), LINE_MAX);
    }
}

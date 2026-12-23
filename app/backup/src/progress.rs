// A running backup as the page shows it (device-backups.md, While it runs):
// the phases, what is read of the total and what is uploaded of the new,
// both in bytes, files done, each speed, and the time left as the engine
// estimates it ("Estimating" for the first minute). Counters only: the job
// writes them as it goes, the page's view reads them; neither waits.

use commonty_backup::estimate::{TimeLeft, TimeShown};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::Mutex;

pub const PHASES: &[&str] = &["Scanning", "Reading and uploading", "Committing", "Checking"];

#[derive(Default)]
pub struct Progress {
    pub phase: AtomicU8,
    pub read: AtomicU64,
    pub read_total: AtomicU64,
    pub uploaded: AtomicU64,
    pub upload_total: AtomicU64,
    pub files: AtomicU64,
    pub files_total: AtomicU64,
    pub paused: AtomicBool,
    // the app is locked and the backup waits for the unlock (store.rs, while_locked)
    pub locked: std::sync::Arc<AtomicBool>,
    // paused by the battery, not the member
    pub power_paused: AtomicBool,
    pub stop: AtomicBool,
    clock: Mutex<Clock>,
}

#[derive(Default)]
struct Clock {
    left: TimeLeft,
    last: Option<(f64, u64, u64)>,
    speeds: (f64, f64),
    shown: Option<TimeShown>,
}

pub fn mono() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

impl Progress {
    pub fn set_phase(&self, p: usize) {
        self.phase.store(p as u8, Relaxed);
    }
    pub fn held(&self) -> bool {
        self.paused.load(Relaxed) || self.power_paused.load(Relaxed)
    }
    // waits while paused; false once stopped
    pub fn wait_go(&self) -> bool {
        while self.held() && !self.stop.load(Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        !self.stop.load(Relaxed)
    }

    // called about once a second by whoever shows it: the speeds over that
    // second and the estimate
    pub fn tick(&self, now: f64) {
        let (r, rt, u, ut) = (self.read.load(Relaxed), self.read_total.load(Relaxed), self.uploaded.load(Relaxed), self.upload_total.load(Relaxed));
        let mut c = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t0, r0, u0)) = c.last {
            let dt = (now - t0).max(0.001);
            c.speeds = (r.saturating_sub(r0) as f64 / dt, u.saturating_sub(u0) as f64 / dt);
        }
        c.last = Some((now, r, u));
        if self.phase.load(Relaxed) == 1 && !self.held() {
            let shown = c.left.update(now, r, rt.max(1), u, ut);
            c.shown = Some(shown);
        }
    }

    pub fn view(&self, kind: &str) -> Value {
        let c = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        let left = match (self.held(), c.shown) {
            (true, _) => json!("paused"),
            (_, Some(TimeShown::Seconds(s))) => json!(s),
            (_, Some(TimeShown::Done)) => json!(0),
            _ => json!("estimating"),
        };
        json!({
            "kind": kind,
            "phases": PHASES,
            "phase": self.phase.load(Relaxed),
            "read": self.read.load(Relaxed),
            "readTotal": self.read_total.load(Relaxed),
            "uploaded": self.uploaded.load(Relaxed),
            "uploadTotal": self.upload_total.load(Relaxed),
            "files": self.files.load(Relaxed),
            "filesTotal": self.files_total.load(Relaxed),
            "readSpeed": c.speeds.0.round() as u64,
            "uploadSpeed": c.speeds.1.round() as u64,
            "paused": self.paused.load(Relaxed),
            "powerPaused": self.power_paused.load(Relaxed),
            "lockedWait": self.locked.load(Relaxed),
            "left": left,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimating_first_then_a_time_and_paused_when_held() {
        let p = Progress::default();
        p.set_phase(1);
        p.read_total.store(1000, Relaxed);
        p.upload_total.store(100, Relaxed);
        p.tick(0.0);
        assert_eq!(p.view("folders")["left"], "estimating");
        for s in 1..=61 {
            p.read.store(s * 5, Relaxed);
            p.uploaded.store(s, Relaxed);
            p.tick(s as f64);
        }
        let v = p.view("folders");
        assert!(v["left"].is_u64(), "{v}");
        assert_eq!(v["readSpeed"], 5);
        p.paused.store(true, Relaxed);
        assert_eq!(p.view("folders")["left"], "paused");
        p.stop.store(true, Relaxed);
        assert!(!p.wait_go());
    }
}

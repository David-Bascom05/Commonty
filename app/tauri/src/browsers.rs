//! What browsers did with Passwords (docs/design/extension.md): when each
//! last used it, kept on this device; and the last few logins filled and
//! saved, by title, only in memory and only until the lock
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// Shown at most
const MOST: usize = 20;
/// Browsers whose last use is kept: the oldest goes first
const MOST_USED: usize = 50;
const FILE: &str = "browsers-used";

#[derive(Clone)]
struct Did {
    key: String,
    what: &'static str,
    id: String,
    title: String,
    at: u64,
}

#[derive(Default)]
struct Held {
    // the sitting `did` is of
    epoch: Option<u64>,
    did: Vec<Did>,
    used: Option<BTreeMap<String, u64>>,
}

#[derive(Default)]
pub struct Browsers {
    held: Mutex<Held>,
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// a file that is not there, or not as we wrote it: no last use is known. It
// decides nothing, it is only shown
fn read(dir: &Path) -> BTreeMap<String, u64> {
    match commonty_storage::kept::read(&dir.join(FILE)) {
        Ok(Some(b)) => serde_json::from_slice(&b).unwrap_or_default(),
        _ => BTreeMap::new(),
    }
}

impl Browsers {
    /// A browser used Passwords now; written once a minute at most
    pub fn used(&self, dir: &Path, key: &str, now: u64) {
        let mut h = guard(&self.held);
        let used = h.used.get_or_insert_with(|| read(dir));
        if used.get(key).is_some_and(|t| now.saturating_sub(*t) < 60) {
            return;
        }
        used.insert(key.to_string(), now);
        while used.len() > MOST_USED {
            let Some(oldest) = used.iter().min_by_key(|(_, t)| **t).map(|(k, _)| k.clone()) else { break };
            used.remove(&oldest);
        }
        let done = serde_json::to_vec(&*used).map_err(|e| e.to_string()).and_then(|b| {
            commonty_agent::server::private_dir(dir).map_err(|e| e.to_string())?;
            commonty_storage::boxes::atomic_write(dir, FILE, &b, None).map_err(|e| e.to_string())
        });
        if let Err(e) = done {
            eprintln!("developer settings: a browser's last use not kept: {e}");
        }
    }

    pub fn last(&self, dir: &Path, key: &str) -> u64 {
        guard(&self.held).used.get_or_insert_with(|| read(dir)).get(key).copied().unwrap_or(0)
    }

    /// A login filled or saved. False when it says nothing new: the code of
    /// a login filled in the same press
    pub fn did(&self, epoch: Option<u64>, key: &str, what: &'static str, id: &str, title: &str, now: u64) -> bool {
        let mut h = guard(&self.held);
        if h.epoch != epoch {
            h.epoch = epoch;
            h.did.clear();
        }
        if what == "code" && h.did.first().is_some_and(|d| d.id == id && d.key == key && now.saturating_sub(d.at) < 5) {
            return false;
        }
        h.did.insert(0, Did { key: key.into(), what, id: id.into(), title: title.into(), at: now });
        h.did.truncate(MOST);
        true
    }

    /// What was done in this sitting, the newest first
    pub fn recent(&self, epoch: Option<u64>) -> Vec<Value> {
        let h = guard(&self.held);
        if epoch.is_none() || h.epoch != epoch {
            return Vec::new();
        }
        h.did.iter().map(|d| json!({ "key": d.key, "what": d.what, "title": d.title, "at": d.at })).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_use_is_kept_and_titles_are_gone_at_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("agent");
        let b = Browsers::default();
        assert_eq!(b.last(&dir, "k"), 0);
        b.used(&dir, "k", 1000);
        b.used(&dir, "k", 1030);
        assert_eq!(b.last(&dir, "k"), 1000, "once a minute");
        b.used(&dir, "k", 1100);
        assert!(b.did(Some(1), "k", "fill", "a", "Bank of Ana", 1100));
        assert!(!b.did(Some(1), "k", "code", "a", "Bank of Ana", 1101), "the same press");
        assert!(b.did(Some(1), "k", "code", "a", "Bank of Ana", 1200));
        assert_eq!(b.recent(Some(1)).len(), 2);
        assert!(b.recent(None).is_empty() && b.recent(Some(2)).is_empty(), "locked, or another sitting");
        let kept = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(!kept.contains("Bank"), "no title on disk: {kept}");
        assert_eq!(Browsers::default().last(&dir, "k"), 1100, "after a restart");
        for i in 0..80 {
            b.used(&dir, &format!("n{i}"), 2000 + i);
        }
        assert_eq!((read(&dir).len(), b.last(&dir, "k"), b.last(&dir, "n79")), (MOST_USED, 0, 2079));
    }
}

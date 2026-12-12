//! The fleet's storing boxes as the storage Worker last signed them
//! (arbiter::boxes_signed): boxes are data, so a box's settings name no
//! peers, and this list is how its repair reaches the others and how its
//! piece server knows them as boxes. Replaced whole on each refresh: a box
//! the Worker no longer lists is no peer from then on.
//!
//! The list counts only for FRESH_FOR after this box last heard and checked
//! it, by its own clock (the Worker signs each entry, not the list's age:
//! trusted time will): a box the Worker dropped while refreshes fail is no
//! peer a day later. The newest list is kept on disk with when it was heard,
//! checked again when read back, so a restart neither forgets it nor makes it
//! young again.
use crate::arbiter::{parse_boxes, FleetBox};
use crate::wire::{now, Key};
use std::path::PathBuf;
use std::sync::RwLock;

pub const FRESH_FOR: u64 = 24 * 60 * 60;

pub const FILE: &str = "boxes-list";

#[derive(Default)]
pub struct Listed {
    // the boxes, and when the list was heard
    heard: RwLock<(Vec<FleetBox>, u64)>,
    // where it is kept, when it is
    kept: Option<PathBuf>,
}

impl Listed {
    pub fn new(boxes: Vec<FleetBox>) -> Listed {
        Listed { heard: RwLock::new((boxes, now())), kept: None }
    }

    // the list kept at `path`, when it is there and still checks out against
    // the Worker's key; kept there from now on
    pub fn kept_at(path: PathBuf, worker_key: &Key) -> Listed {
        let heard = read_kept(&path, worker_key).unwrap_or_default();
        Listed { heard: RwLock::new(heard), kept: Some(path) }
    }

    pub fn replace(&self, boxes: Vec<FleetBox>) {
        self.replace_at(boxes, now());
    }

    pub fn replace_at(&self, boxes: Vec<FleetBox>, at: u64) {
        *self.heard.write().unwrap_or_else(|e| e.into_inner()) = (boxes, at);
    }

    // a list heard now, as the Worker sent it: kept on disk too
    pub fn heard(&self, text: &str, boxes: Vec<FleetBox>) {
        let at = now();
        if let Some(path) = &self.kept {
            let tmp = path.with_extension("tmp");
            let done = std::fs::write(&tmp, format!("{at}\n{text}")).and_then(|_| std::fs::rename(&tmp, path));
            if let Err(e) = done {
                eprintln!("boxes list: not kept: {e}");
            }
        }
        self.replace_at(boxes, at);
    }

    // the boxes while the list is fresh; none once it is not
    pub fn boxes(&self) -> Vec<FleetBox> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        if fresh(h.1, now()) {
            h.0.clone()
        } else {
            Vec::new()
        }
    }

    pub fn has(&self, key: &Key) -> bool {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        fresh(h.1, now()) && h.0.iter().any(|b| &b.key == key)
    }
}

fn fresh(at: u64, t: u64) -> bool {
    at > 0 && t.saturating_sub(at) < FRESH_FOR
}

pub fn read_kept(path: &PathBuf, worker_key: &Key) -> Option<(Vec<FleetBox>, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (at, list) = text.split_once('\n')?;
    Some((parse_boxes(list, worker_key).ok()?, at.parse().ok()?))
}

// The box's status: whether the kept list is too old to count at `t` (or
// missing), and how many other boxes it names while it counts
pub fn kept_status(path: &PathBuf, worker_key: &Key, me: &str, t: u64) -> (bool, usize) {
    match read_kept(path, worker_key) {
        Some((boxes, at)) if fresh(at, t) => (false, boxes.iter().filter(|b| b.name != me).count()),
        _ => (true, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arbiter::box_message;
    use crate::wire::hex;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed_list(worker: &SigningKey, names: &[(&str, [u8; 32])]) -> String {
        let boxes: Vec<_> = names
            .iter()
            .map(|(name, key)| {
                let sig = worker.sign(box_message(name, key, 10).as_bytes());
                serde_json::json!({ "name": name, "key": hex(key), "at": 10, "sig": hex(&sig.to_bytes()) })
            })
            .collect();
        serde_json::json!({ "boxes": boxes }).to_string()
    }

    // A list heard within a day counts, kept across a restart with when it was
    // heard; one older than a day grants no box anything, nor does a kept one
    // whose signatures do not check out; a refresh without a box drops it
    #[test]
    fn a_list_counts_for_a_day_after_it_was_heard_and_a_restart_keeps_its_age() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let worker = SigningKey::from_bytes(&[9; 32]);
        let wk = worker.verifying_key().to_bytes();
        let text = signed_list(&worker, &[("home1", [1; 32]), ("home2", [2; 32])]);
        let l = Listed::kept_at(path.clone(), &wk);
        assert!(!l.has(&[1; 32]) && l.boxes().is_empty(), "nothing heard yet");
        l.heard(&text, parse_boxes(&text, &wk).unwrap());
        assert!(l.has(&[1; 32]) && l.has(&[2; 32]));
        assert_eq!(kept_status(&path, &wk, "home1", now()), (false, 1));

        // restarted: the kept list, with its age
        let again = Listed::kept_at(path.clone(), &wk);
        assert!(again.has(&[2; 32]));
        let old = now() - FRESH_FOR - 1;
        std::fs::write(&path, format!("{old}\n{text}")).unwrap();
        let aged = Listed::kept_at(path.clone(), &wk);
        assert!(!aged.has(&[2; 32]) && aged.boxes().is_empty(), "a list older than a day still counts");
        assert_eq!(kept_status(&path, &wk, "home1", now()), (true, 0));

        // a kept list another key signed is not taken
        let forged = signed_list(&SigningKey::from_bytes(&[7; 32]), &[("home9", [9; 32])]);
        std::fs::write(&path, format!("{}\n{forged}", now())).unwrap();
        assert!(!Listed::kept_at(path.clone(), &wk).has(&[9; 32]));

        // in memory too: aged out, then a refresh without home2 drops it
        l.replace_at(l.boxes(), old);
        assert!(!l.has(&[1; 32]));
        let fewer = signed_list(&worker, &[("home1", [1; 32])]);
        l.heard(&fewer, parse_boxes(&fewer, &wk).unwrap());
        assert!(l.has(&[1; 32]) && !l.has(&[2; 32]));
    }
}

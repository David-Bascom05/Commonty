//! Places kept for some callers, with a total and a most for each: what one
//! caller holds never takes another's.
use crate::NodeKey;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Lane {
    total: usize,
    each: usize,
    held: Arc<Mutex<HashMap<NodeKey, usize>>>,
}

/// One place, given back when dropped.
pub struct Pass {
    key: NodeKey,
    held: Arc<Mutex<HashMap<NodeKey, usize>>>,
}

impl Lane {
    pub fn new(total: usize, each: usize) -> Lane {
        Lane { total, each, held: Arc::default() }
    }

    pub fn take(&self, key: NodeKey) -> Option<Pass> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let mine = held.get(&key).copied().unwrap_or(0);
        if mine >= self.each || held.values().sum::<usize>() >= self.total {
            return None;
        }
        held.insert(key, mine + 1);
        Some(Pass { key, held: self.held.clone() })
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = held.get_mut(&self.key) {
            *n -= 1;
            if *n == 0 {
                held.remove(&self.key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_caller_never_takes_anothers_place() {
        let lane = Lane::new(4, 2);
        let (a, b, c) = (NodeKey([1; 32]), NodeKey([2; 32]), NodeKey([3; 32]));
        let first = lane.take(a).unwrap();
        let _second = lane.take(a).unwrap();
        assert!(lane.take(a).is_none(), "past its own share");
        let _b = (lane.take(b).unwrap(), lane.take(b).unwrap());
        assert!(lane.take(c).is_none(), "past the total");
        drop(first);
        assert!(lane.take(c).is_some());
        assert!(lane.take(a).is_some());
    }
}

//! The Worker's own copy of the public, signed read-only answers (the log,
//! the roots, ban and removed tables), so a poll does not cost a Durable
//! Object request each time (docs/internal/cloudflare-budget.md). Each is
//! kept `FRESH_SECS` per isolate: a ban or a new root reaches a reader at
//! most that much later. Every answer is signed or checked whole by its
//! reader, so a kept one can only be late, never wrong.

use std::collections::BTreeMap;

/// how long a kept answer is served
pub const FRESH_SECS: u64 = 60;
/// how many answers an isolate keeps (one per distinct query)
pub const MOST_KEPT: usize = 64;

/// Whether a request's answer may be kept: a GET of one of the public
/// tables, unless the reader asks past the kept answers (`fresh`: a device
/// that must read its own writes)
pub fn keepable(method: &str, path: &str, query: Option<&str>) -> bool {
    method == "GET"
        && matches!(path, "/v1/log" | "/v1/roots" | "/v1/policies" | "/v1/removed")
        && !query.unwrap_or("").split('&').any(|p| p == "fresh=1")
}

/// Whether a request is for nothing the Durable Object serves: the object
/// answers only under /v1/ (and the held page), so the rest is a 404 here
pub fn nothing_here(path: &str) -> bool {
    !path.starts_with("/v1/") && path != crate::held::PAGE_PATH
}

#[derive(Default)]
pub struct Kept {
    answers: BTreeMap<String, (u64, String)>,
}

impl Kept {
    pub fn get(&self, key: &str, now: u64) -> Option<&str> {
        self.answers.get(key).filter(|(until, _)| now < *until).map(|(_, b)| b.as_str())
    }

    pub fn put(&mut self, key: String, body: String, now: u64) {
        self.answers.retain(|_, (until, _)| now < *until);
        // full: the one that runs out first goes, never all of them
        if self.answers.len() >= MOST_KEPT && !self.answers.contains_key(&key) {
            let first = self.answers.iter().min_by_key(|(_, (until, _))| *until).map(|(k, _)| k.clone());
            if let Some(first) = first { self.answers.remove(&first); }
        }
        self.answers.insert(key, (now + FRESH_SECS, body));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_public_tables_are_kept() {
        assert!(keepable("GET", "/v1/log", Some("from=3&limit=500")));
        assert!(keepable("GET", "/v1/policies", None));
        assert!(!keepable("GET", "/v1/log", Some("from=3&limit=500&fresh=1")));
        assert!(!keepable("POST", "/v1/log", None));
        assert!(!keepable("GET", "/v1/info", None));
        assert!(!keepable("GET", "/v1/batch", None));
        assert!(nothing_here("/"));
        assert!(!nothing_here("/v1/info"));
    }

    #[test]
    fn an_answer_is_kept_for_its_time_and_no_longer() {
        let mut k = Kept::default();
        k.put("/v1/log?from=3".into(), "a".into(), 100);
        assert_eq!(k.get("/v1/log?from=3", 100 + FRESH_SECS - 1), Some("a"));
        assert_eq!(k.get("/v1/log?from=3", 100 + FRESH_SECS), None);
        assert_eq!(k.get("/v1/log?from=4", 100), None);
    }

    #[test]
    fn the_kept_answers_stay_bounded() {
        let mut k = Kept::default();
        for i in 0..(MOST_KEPT * 3) {
            k.put(format!("/v1/log?from={i}"), "x".into(), 100);
        }
        assert!(k.answers.len() <= MOST_KEPT);
    }

    // one more than fits drops one, not every table kept
    #[test]
    fn a_full_cache_keeps_the_rest() {
        let mut k = Kept::default();
        k.put("first".into(), "1".into(), 10);
        for i in 0..MOST_KEPT {
            k.put(format!("{i}"), "x".into(), 11);
        }
        assert_eq!(k.answers.len(), MOST_KEPT);
        assert!(k.get("first", 11).is_none() && k.get("0", 11).is_some());
    }
}

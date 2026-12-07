// Caches (docs/design/ci.md, Artifacts and caches), as GitHub's work: a run
// restores by its key, then by each restore key as a prefix, newest first,
// from its own ref's caches, then its base branch's (a pull request), then
// the default branch's; it saves only into its own ref's. So a pull
// request's cache never replaces the default branch's: only a trusted
// default-branch run, not from a fork, writes there
// (commonty_ci_core::publish_protected_cache). Nothing expires unless the
// owner set an expiry; caches count against the owner's storage.

use crate::event::Event;
use serde::{Deserialize, Serialize};

pub const LONGEST_KEY: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// the ref it was saved from: refs/heads/<b>, refs/tags/<t> or refs/pull/<n>/head
    pub scope: String,
    pub key: String,
    /// the cache's `version` (its paths and compression), as GitHub's
    pub version: String,
    /// SHA-256 of the stored archive
    pub object: String,
    pub size: u64,
    pub created: u64,
}

pub fn key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= LONGEST_KEY && !key.contains(',') && !key.chars().any(char::is_control)
}

/// The scope a run saves into.
pub fn write_scope(event: &Event) -> String {
    event.git_ref.clone()
}

/// The scopes a run restores from, in order.
pub fn read_scopes(event: &Event, default_branch: &str) -> Vec<String> {
    let mut out = vec![event.git_ref.clone()];
    if let Some(base) = &event.base_ref {
        out.push(format!("refs/heads/{base}"));
    }
    out.push(format!("refs/heads/{default_branch}"));
    out.dedup();
    let mut seen = Vec::new();
    for s in out {
        if !seen.contains(&s) {
            seen.push(s);
        }
    }
    seen
}

/// Whether this run may save. A pull request's run (`pull_request`, from a
/// fork or not) saves only into its own `refs/pull/<n>/head`;
/// `pull_request_target` and fork events save nowhere. Only a trusted run
/// of any other event saves into a branch's or tag's scope, and into the
/// default branch's only as `publish_protected_cache` allows.
pub fn may_save(event: &Event, default_branch: &str, trusted: bool) -> bool {
    let scope = write_scope(event);
    let pull = event.name.starts_with("pull_request");
    if pull || event.fork {
        return event.name == "pull_request"
            && scope.starts_with("refs/pull/")
            && scope.ends_with("/head")
            && scope[10..scope.len() - 5].bytes().all(|b| b.is_ascii_digit())
            && scope.len() > 15;
    }
    if !trusted || !(scope.starts_with("refs/heads/") || scope.starts_with("refs/tags/")) {
        return false;
    }
    if scope == format!("refs/heads/{default_branch}") {
        return commonty_ci_core::publish_protected_cache(event.fork, true, trusted);
    }
    true
}

/// GitHub's lookup: exact key in each scope first, then each restore key as
/// a prefix, newest first; the version must match.
pub fn restore<'a>(entries: &'a [Entry], scopes: &[String], key: &str, restore_keys: &[String], version: &str) -> Option<&'a Entry> {
    for scope in scopes {
        let here: Vec<&Entry> = entries.iter().filter(|e| &e.scope == scope && e.version == version).collect();
        if let Some(e) = here.iter().filter(|e| e.key == key).max_by_key(|e| e.created) {
            return Some(e);
        }
        for prefix in restore_keys {
            if let Some(e) = here.iter().filter(|e| e.key.starts_with(prefix.as_str())).max_by_key(|e| e.created) {
                return Some(e);
            }
        }
    }
    None
}

/// Saving never replaces an entry: a key already saved in that scope stays
/// (as GitHub's caches are immutable).
pub fn save(entries: &mut Vec<Entry>, entry: Entry) -> Result<(), String> {
    if !key_ok(&entry.key) {
        return Err("a cache key is 1 to 512 characters, no commas".into());
    }
    if entries.iter().any(|e| e.scope == entry.scope && e.key == entry.key && e.version == entry.version) {
        return Err(format!("cache {} already saved for {}", entry.key, entry.scope));
    }
    entries.push(entry);
    Ok(())
}

/// The owner's optional expiry: entries older than `days` go; None keeps
/// everything.
pub fn expired(entries: &[Entry], days: Option<u32>, now: u64) -> Vec<&Entry> {
    match days {
        None => vec![],
        Some(d) => entries.iter().filter(|e| e.created + u64::from(d) * 86_400 < now).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Repo;

    fn repo() -> Repo {
        Repo { owner: "david".into(), name: "tool".into(), default_branch: "main".into(), public: true }
    }
    fn entry(scope: &str, key: &str, created: u64) -> Entry {
        Entry { scope: scope.into(), key: key.into(), version: "v".into(), object: "o".repeat(64), size: 1, created }
    }

    #[test]
    fn a_pull_request_reads_main_and_writes_only_its_own() {
        let r = repo();
        let pr = Event::pull_request(&r, false, "opened", 3, "t", "main", &"a".repeat(40), "x", &"b".repeat(40), None, false, "l", "l", None);
        assert_eq!(read_scopes(&pr, "main"), vec!["refs/pull/3/head", "refs/heads/main"]);
        assert_eq!(write_scope(&pr), "refs/pull/3/head");
        assert!(may_save(&pr, "main", true));
        // pull_request_target runs on the base branch's ref: it cannot write main's
        let target = Event::pull_request(&r, true, "opened", 3, "t", "main", &"a".repeat(40), "x", &"b".repeat(40), None, false, "l", "l", None);
        assert_eq!(write_scope(&target), "refs/heads/main");
        assert!(!may_save(&target, "main", true));
        let push = Event::push(&r, "refs/heads/main", &"0".repeat(40), &"b".repeat(40), false, "david", None, vec![]);
        assert!(may_save(&push, "main", true));
        assert!(!may_save(&push, "main", false));
        // a fork's pull request: its own scope only; never a branch's
        let them = Repo { owner: "stranger".into(), ..r.clone() };
        let fork = Event::pull_request(&r, false, "opened", 4, "t", "main", &"a".repeat(40), "x", &"b".repeat(40), Some(&them), false, "s", "s", None);
        assert!(may_save(&fork, "main", false));
        let mut forged = fork.clone();
        forged.git_ref = "refs/heads/release".into();
        assert!(!may_save(&forged, "main", true));
        let mut forged_pr = pr.clone();
        forged_pr.git_ref = "refs/heads/dev".into();
        assert!(!may_save(&forged_pr, "main", true));
        // other branches and tags: trusted runs only
        let dev = Event::push(&r, "refs/heads/dev", &"0".repeat(40), &"b".repeat(40), false, "david", None, vec![]);
        assert!(may_save(&dev, "main", true));
        assert!(!may_save(&dev, "main", false));
        let mut fork_push = dev.clone();
        fork_push.fork = true;
        assert!(!may_save(&fork_push, "main", true));
        let mut entries = vec![entry("refs/heads/main", "deps-1", 1), entry("refs/heads/main", "deps-2", 5)];
        let got = restore(&entries, &read_scopes(&pr, "main"), "deps-3", &["deps-".into()], "v").unwrap();
        assert_eq!(got.key, "deps-2");
        save(&mut entries, entry("refs/pull/3/head", "deps-3", 6)).unwrap();
        // the pull request's entry is read only by the pull request
        assert_eq!(restore(&entries, &read_scopes(&push, "main"), "deps-3", &[], "v"), None);
        assert!(save(&mut entries, entry("refs/heads/main", "deps-2", 9)).is_err());
        assert_eq!(expired(&entries, None, 10_000_000).len(), 0);
        assert_eq!(expired(&entries, Some(1), 86_400 + 2).len(), 1);
    }
}

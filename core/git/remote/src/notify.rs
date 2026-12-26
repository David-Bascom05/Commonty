// Notifications (git.md, Notifications): made on this device from the signed
// records it reads, never sent by a box. What a member hears of: their own
// repositories' activity, others' repositories they watch, and every thread
// they take part in or are mentioned in, wherever it is. Nothing they did
// themselves. Read up to a time kept on the device.

use crate::app::Local;
use crate::collabapp::{held, names, Held};
use crate::record::Key;
use crate::storage::Storage;
use commonty_git_core::collab::{self, Kind, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// How closely a repository is followed, as on GitHub
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Watch {
    // everything on it
    All,
    // threads the member takes part in, and mentions of them
    Participating,
    // nothing
    Ignore,
}

/// What the device keeps of notifications (`notify.json` in its git folder)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Kept {
    // "owner/repo" (the repository's key) and how it is watched; a member's
    // own repositories are watched All unless said otherwise, others'
    // Participating
    #[serde(default)]
    pub watch: BTreeMap<String, Watch>,
    // others' repositories the member wrote in: where to look for replies
    #[serde(default)]
    pub took_part: std::collections::BTreeSet<String>,
    // read up to this time (seconds)
    #[serde(default)]
    pub read: u64,
    // told of stars on the member's own repositories; off unless asked for
    #[serde(default)]
    pub stars: bool,
}

impl Kept {
    pub fn load(local: &Local) -> Kept {
        std::fs::read(local.dir.join("notify.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self, local: &Local) -> Result<(), String> {
        let b = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&local.dir).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&local.dir, "notify.json", &b, None).map_err(|e| e.to_string())
    }
}

// Read, changed and written with no other change of this process between
fn change(local: &Local, f: impl FnOnce(&mut Kept) -> bool) -> Result<(), String> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = Kept::load(local);
    if f(&mut k) { k.save(local) } else { Ok(()) }
}

pub fn key_of(owner: &str, repo: &str) -> String {
    format!("{owner}/{}", commonty_git_core::name::repo_key(repo))
}

// the member wrote in someone else's repository: replies there are heard
pub fn took_part(local: &Local, owner: &str, repo: &str) {
    if owner == local.username {
        return;
    }
    let _ = change(local, |k| k.took_part.insert(key_of(owner, repo)));
}

/// One thing that happened
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub owner: String,
    pub repo: String,
    pub number: u64,
    pub pull: bool,
    pub title: String,
    pub what: &'static str,
    pub by: Key,
    pub time: u64,
    pub text: String,
    pub why: &'static str,
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

// a short line of a comment or a description
fn snippet(b: &[u8]) -> String {
    let t = text(b);
    let line = t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut s: String = line.chars().take(140).collect();
    if line.chars().count() > 140 {
        s.push('…');
    }
    s
}

// whether `text` mentions @username as a word
pub fn mentions(text: &str, username: &str) -> bool {
    let needle = format!("@{username}");
    text.match_indices(&needle).any(|(i, _)| {
        let before = text[..i].chars().last();
        let after = text[i + needle.len()..].chars().next();
        before.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_'))
            && after.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_'))
    })
}

/// The events of one repository's records a member hears of at `watch`,
/// newest first: none of their own
pub fn events_of(owner: &str, repo: &str, fold: &collab::Fold, me: &Key, username: &str, watch: Watch) -> Vec<Event> {
    let mut out = Vec::new();
    if watch == Watch::Ignore {
        return out;
    }
    for t in fold.threads.iter().filter(|t| t.hidden != 2) {
        let mentioned = mentions(&text(&t.body), username) || t.comments.iter().any(|c| c.hidden == 0 && mentions(&text(&c.text), username));
        let part = t.author == *me
            || t.assignees.contains(me)
            || t.reviewers.contains(me)
            || t.comments.iter().any(|c| c.author == *me)
            || t.reviews.iter().any(|r| r.author == *me);
        let why = if t.author == *me {
            "yours"
        } else if mentioned {
            "mention"
        } else if part {
            "participating"
        } else {
            "watching"
        };
        if watch == Watch::Participating && why == "watching" {
            continue;
        }
        let ev = |what: &'static str, by: Key, time: u64, body: &[u8]| Event {
            owner: owner.to_string(),
            repo: repo.to_string(),
            number: t.number,
            pull: t.kind == Kind::Pull,
            title: text(&t.title),
            what,
            by,
            time,
            text: snippet(body),
            why,
        };
        out.push(ev("opened", t.author, t.time, &t.body));
        for c in t.comments.iter().filter(|c| c.hidden == 0) {
            out.push(ev("commented", c.author, c.time, &c.text));
        }
        for r in &t.reviews {
            let what = match r.verdict {
                Verdict::Approve => "approved",
                Verdict::Changes => "asked for changes",
                Verdict::Comment => "reviewed",
            };
            out.push(ev(what, r.author, r.time, &r.text));
        }
        if let Some(m) = &t.merged {
            out.push(ev("merged", m.by, m.time, b""));
        } else if t.state != 0 {
            if let Some(by) = t.state_by {
                out.push(ev("closed", by, t.updated, b""));
            }
        }
    }
    out.retain(|e| e.by != *me);
    out.sort_by(|a, b| b.time.cmp(&a.time).then(b.number.cmp(&a.number)));
    out
}

// the repositories to look in, with how each is watched: the member's own,
// and others' they watch or took part in
fn followed(c: &mut dyn Storage, local: &Local, kept: &Kept) -> Vec<(String, String, Watch)> {
    let mut out = Vec::new();
    for m in crate::repo::list(c) {
        let w = kept.watch.get(&key_of(&local.username, &m.repo)).copied().unwrap_or(Watch::All);
        out.push((local.username.clone(), m.repo.clone(), w));
    }
    let mut others: BTreeMap<String, Watch> = kept.took_part.iter().map(|k| (k.clone(), Watch::Participating)).collect();
    for (k, w) in &kept.watch {
        if !k.starts_with(&format!("{}/", local.username)) {
            others.insert(k.clone(), *w);
        }
    }
    for (k, w) in others {
        if let Some((o, r)) = k.split_once('/') {
            out.push((o.to_string(), r.to_string(), w));
        }
    }
    out
}

/// What the member hears of now: the newest events (at most `most`), how
/// many are unread, and each repository's watch
pub fn list(c: &mut dyn Storage, local: &Local, most: usize) -> Value {
    let kept = Kept::load(local);
    let me = c.owner();
    let mut all = Vec::new();
    let mut by_names: BTreeMap<Key, String> = BTreeMap::new();
    for (owner, repo, watch) in followed(c, local, &kept) {
        if watch == Watch::Ignore {
            continue;
        }
        let h: Held = match held(c, local, &owner, &repo, false) {
            Ok(Some(h)) => h,
            _ => continue,
        };
        by_names.extend(names(c, local, Some(&h)));
        // a repository's own name as its owner gave it
        let shown = if h.mine { crate::repo::locate(c, &repo).0.map(|(_, m)| m.repo).unwrap_or(repo.clone()) } else { repo.clone() };
        if kept.stars && h.mine && h.public {
            let given = crate::stars::given(c, local, &repo);
            for s in given {
                if let Some(u) = local.names.as_ref().and_then(|n| n.name_of(&s.who)) {
                    by_names.insert(s.who, u);
                }
                all.push(Event { owner: owner.clone(), repo: shown.clone(), number: 0, pull: false, title: shown.clone(), what: "starred", by: s.who, time: s.time, text: String::new(), why: "yours" });
            }
        }
        all.extend(events_of(&owner, &shown, &h.fold, &me, &local.username, watch));
    }
    all.sort_by_key(|e| std::cmp::Reverse(e.time));
    // the runs that failed, the moment they did (this device sends the jobs)
    let failed = crate::dispatch::Queue::at(&local.dir).runs().notices();
    let mut sites = Vec::new();
    if local.sites.is_some() {
        for (_, repo, watch) in followed(c, local, &kept).into_iter().filter(|(o, ..)| *o == local.username) {
            if watch == Watch::Ignore {
                continue;
            }
            match crate::siteapp::notices(c, local, &repo) {
                Ok(its) => sites.extend(its.into_iter().map(|n| (repo.clone(), n))),
                Err(e) => eprintln!("git: the site of {repo}: {e}"),
            }
        }
    }
    let unread = sites.iter().filter(|(_, n)| n.at > kept.read).count() + all.iter().filter(|e| e.time > kept.read).count() + failed.iter().filter(|f| f.at > kept.read).count();
    all.truncate(most);
    let who = |k: &Key| by_names.get(k).cloned().unwrap_or_else(|| format!("member {}", &crate::record::hex(k)[..8]));
    let mut items: Vec<Value> = failed
        .iter()
        .map(|f| json!({
            "owner": local.username, "repo": f.repo, "number": 0, "pull": false, "title": f.workflow,
            "what": "ci failed", "by": "CI", "time": f.at, "text": format!("failed: {}", f.job), "why": "yours",
            "unread": f.at > kept.read, "commit": f.commit,
        }))
        .chain(sites.iter().map(|(repo, n)| json!({
            "owner": local.username, "repo": repo, "number": 0, "pull": false, "title": n.label,
            "what": n.what, "by": "Site", "time": n.at, "text": n.summary, "why": "yours",
            "unread": n.at > kept.read, "commit": n.commit,
        })))
        .collect();
    let mut out = json!({
        "unread": unread,
        "read": kept.read,
        "items": all.iter().map(|e| json!({
            "owner": e.owner, "repo": e.repo, "number": e.number, "pull": e.pull, "title": e.title,
            "what": e.what, "by": who(&e.by), "time": e.time, "text": e.text, "why": e.why,
            "unread": e.time > kept.read,
        })).collect::<Vec<_>>(),
    });
    if let Some(all) = out["items"].as_array_mut() {
        items.append(all);
        items.sort_by_key(|i| std::cmp::Reverse(i["time"].as_u64()));
        items.truncate(most);
        *all = items;
    }
    out
}

/// Everything up to `upto` read
pub fn read_up_to(local: &Local, upto: u64) -> Result<(), String> {
    change(local, |k| {
        let newer = upto > k.read;
        k.read = upto.max(k.read);
        newer
    })
}

/// How a repository is watched, as the member set it or by default
pub fn watch_of(local: &Local, owner: &str, repo: &str) -> Watch {
    let k = Kept::load(local);
    k.watch.get(&key_of(owner, repo)).copied().unwrap_or(if owner == local.username { Watch::All } else { Watch::Participating })
}

pub fn stars_told(local: &Local) -> bool {
    Kept::load(local).stars
}

pub fn set_stars(local: &Local, on: bool) -> Result<(), String> {
    let mut k = Kept::load(local);
    k.stars = on;
    k.save(local)
}

pub fn set_watch(local: &Local, owner: &str, repo: &str, w: Watch) -> Result<(), String> {
    change(local, |k| k.watch.insert(key_of(owner, repo), w) != Some(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_is_a_word() {
        assert!(mentions("thanks @ann!", "ann"));
        assert!(mentions("@ann", "ann"));
        assert!(!mentions("@anna look", "ann"));
        assert!(!mentions("mail@ann.org", "ann"));
        assert!(!mentions("@ann-b", "ann"));
    }
}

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

pub mod heard;

/// What custom watching has a switch for
pub const KINDS: [&str; 5] = ["issues", "pulls", "releases", "pushes", "runs"];
const ISSUES: usize = 0;
const PULLS: usize = 1;
const RELEASES: usize = 2;
const PUSHES: usize = 3;
const RUNS: usize = 4;

/// How closely a repository is followed, as on GitHub
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum Watch {
    // everything on it
    All,
    // threads the member takes part in, and mentions of them
    Participating,
    // nothing
    Ignore,
    // what they take part in, and every one of the KINDS switched on
    Custom([bool; KINDS.len()]),
}

impl Watch {
    /// "all", "participating", "ignore", or "custom" and its kinds:
    /// "custom-issues-releases"
    pub fn word(&self) -> String {
        match self {
            Watch::All => "all".into(),
            Watch::Participating => "participating".into(),
            Watch::Ignore => "ignore".into(),
            Watch::Custom(on) => std::iter::once("custom").chain(KINDS.iter().zip(on).filter(|(_, on)| **on).map(|(k, _)| *k)).collect::<Vec<_>>().join("-"),
        }
    }

    pub fn of(word: &str) -> Option<Watch> {
        Some(match word {
            "all" => Watch::All,
            "participating" => Watch::Participating,
            "ignore" => Watch::Ignore,
            w => {
                let mut parts = w.split('-');
                parts.next().filter(|p| *p == "custom")?;
                let mut on = [false; KINDS.len()];
                for p in parts {
                    on[KINDS.iter().position(|k| *k == p)?] = true;
                }
                Watch::Custom(on)
            }
        })
    }

    // whether every event of a kind is heard, and not only what the member
    // takes part in
    fn hears(&self, kind: usize) -> bool {
        match self {
            Watch::All => true,
            Watch::Custom(on) => on[kind],
            Watch::Participating | Watch::Ignore => false,
        }
    }
}

impl From<Watch> for String {
    fn from(w: Watch) -> String {
        w.word()
    }
}

impl TryFrom<String> for Watch {
    type Error = String;
    fn try_from(w: String) -> Result<Watch, String> {
        Watch::of(&w).ok_or_else(|| "watch all, participating, ignore or custom".into())
    }
}

/// A member's choices for a repository that is not in their own space, read
/// from their own files by whoever opened it, and where they are kept
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theirs {
    pub place: String,
    pub said: heard::Said,
}

/// What the device keeps of notifications (`notify.json` in its git folder)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Kept {
    // "owner/repo" (the repository's key) and how it is watched, as versions
    // that kept it on one device wrote it: what `heard` has counts before it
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

/// The events of one repository's threads a member hears of at `watch`, but
/// for the `threads` they follow or muted; newest first, none of their own
pub fn events_of(owner: &str, repo: &str, fold: &collab::Fold, me: &Key, username: &str, watch: Watch, threads: &BTreeMap<u64, bool>) -> Vec<Event> {
    let mut out = Vec::new();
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
        } else if threads.get(&t.number) == Some(&true) {
            "following"
        } else {
            "watching"
        };
        let all = watch.hears(if t.kind == Kind::Pull { PULLS } else { ISSUES });
        if !threads.get(&t.number).copied().unwrap_or(all || (watch != Watch::Ignore && why != "watching")) {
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

// how a repository is watched with nothing said: a member's own, All
fn usual(local: &Local, owner: &str) -> Watch {
    if owner == local.username && owner == local.writer() { Watch::All } else { Watch::Participating }
}

// what the member said of a repository: in their own files, else on this
// device before those were kept, else nothing
fn said_of(local: &Local, kept: &Kept, own: &BTreeMap<String, heard::Said>, owner: &str, repo: &str) -> heard::Said {
    let place = key_of(owner, repo);
    let mut said = match &local.theirs {
        Some(t) => t.said.clone(),
        None => own.get(&place).cloned().unwrap_or_default(),
    };
    said.watch = said.watch.or_else(|| kept.watch.get(&place).copied());
    said
}

// a repository to look in, and how it is heard
struct Followed {
    owner: String,
    repo: String,
    watch: Watch,
    threads: BTreeMap<u64, bool>,
}

// the member's own repositories, and others' they said something of or took
// part in
fn followed(c: &mut dyn Storage, local: &Local, kept: &Kept) -> Vec<Followed> {
    let own = if local.theirs.is_some() { BTreeMap::new() } else { heard::all(c) };
    let mut at: Vec<(String, String)> = crate::repo::list(c).into_iter().map(|m| (local.username.clone(), m.repo)).collect();
    if local.theirs.is_none() {
        let mine = format!("{}/", local.username);
        // (an organisation's are looked in from its own space)
        let record = |k: &str| k.split('/').next().is_some_and(|o| o.len() == 64);
        let others: std::collections::BTreeSet<&String> = kept.took_part.iter().chain(kept.watch.keys()).chain(own.keys().filter(|k| !record(k))).filter(|k| !k.starts_with(&mine)).collect();
        at.extend(others.into_iter().filter_map(|k| k.split_once('/')).map(|(o, r)| (o.to_string(), r.to_string())));
    }
    at.into_iter()
        .map(|(owner, repo)| {
            let said = said_of(local, kept, &own, &owner, &repo);
            Followed { watch: said.watch.unwrap_or(usual(local, &owner)), threads: said.threads, owner, repo }
        })
        .filter(|f| f.watch != Watch::Ignore || f.threads.values().any(|follow| *follow))
        .collect()
}

// the releases and pushes of a repository, those of the KINDS that are heard
fn published(c: &mut dyn Storage, local: &Local, f: &Followed, h: &Held, shown: &str) -> Vec<Event> {
    let ev = |what: &'static str, title: String, by: Key, time: u64| Event {
        owner: f.owner.clone(),
        repo: shown.to_string(),
        number: 0,
        pull: false,
        title,
        what,
        by,
        time,
        text: String::new(),
        why: "watching",
    };
    let called = |name: &str, tag: &str| if name.is_empty() { tag.to_string() } else { name.to_string() };
    let mut out = Vec::new();
    if !h.mine {
        // another member's, as the site has it: nobody but them publishes it
        let Some(site) = local.site.as_ref().filter(|_| h.verified) else { return out };
        let ask = |what: &str| crate::collabapp::site_get(site, &format!("repos/{}/{}/{what}", f.owner, f.repo)).unwrap_or_default();
        if f.watch.hears(RELEASES) {
            for r in ask("releases")["releases"].as_array().into_iter().flatten() {
                let word = |k: &str| r[k].as_str().unwrap_or_default();
                out.push(ev("released", called(word("name"), word("tag")), h.owner, r["created"].as_u64().unwrap_or(0)));
            }
        }
        if f.watch.hears(PUSHES) {
            for b in ask("branches").as_array().into_iter().flatten() {
                out.push(ev("pushed", b["name"].as_str().unwrap_or_default().to_string(), h.owner, b["commit"]["committer"]["time"].as_u64().unwrap_or(0)));
            }
        }
        return out;
    }
    let (owner, signers) = (c.owner(), c.signers());
    let mut found: Vec<(&'static str, String, Key, u64)> = Vec::new();
    if f.watch.hears(RELEASES) {
        let mut a = crate::repo::area(c, &f.repo, h.public);
        for (r, signer) in crate::signed::newest_signed::<crate::releases::Release>(a.as_mut(), &owner, &f.repo, &signers).into_values().filter(|(r, _)| !r.deleted && !r.draft) {
            found.push(("released", called(&r.name, &r.tag), signer, r.created));
        }
    }
    if f.watch.hears(PUSHES) {
        let l = crate::repo::Loaded::load(crate::repo::area(c, &f.repo, h.public).as_mut(), &owner, &f.repo, &signers);
        for t in l.refs.into_values().flatten().map(|(_, t)| t) {
            // a merge is told as one
            if let Some(branch) = t.refname.strip_prefix("refs/heads/").filter(|_| t.target.is_some() && t.protection.pull == 0) {
                found.push(("pushed", branch.to_string(), t.signer, t.time));
            }
        }
    }
    // one's own space: only the owner writes there. An organisation's:
    // whoever's device signed it
    let by = |signer: &Key| match c.people() {
        Some(p) => p.devices.iter().find(|(k, d)| *k == signer || d.contains(signer)).map_or(h.owner, |(k, _)| *k),
        None => h.owner,
    };
    out.extend(found.into_iter().map(|(what, title, signer, time)| ev(what, title, by(&signer), time)));
    out
}

/// What the member hears of now: the newest events (at most `most`), how
/// many are unread, and each repository's watch
pub fn list(c: &mut dyn Storage, local: &Local, most: usize) -> Value {
    let kept = Kept::load(local);
    let me = c.me();
    let mut all = Vec::new();
    let mut by_names: BTreeMap<Key, String> = BTreeMap::new();
    let own = if local.theirs.is_some() { BTreeMap::new() } else { heard::all(c) };
    for f in followed(c, local, &kept) {
        let (owner, repo) = (f.owner.clone(), f.repo.clone());
        let h: Held = match held(c, local, &owner, &repo, false) {
            Ok(Some(h)) => h,
            _ => continue,
        };
        by_names.extend(names(c, local, Some(&h)));
        // a repository's own name as its owner gave it
        let shown = if h.mine { crate::repo::locate(c, &repo).0.map(|(_, m)| m.repo).unwrap_or(repo.clone()) } else { repo.clone() };
        if kept.stars && h.mine && h.public && f.watch != Watch::Ignore {
            let given = crate::stars::given(c, local, &repo);
            for s in given {
                if let Some(u) = local.names.as_ref().and_then(|n| n.name_of(&s.who)) {
                    by_names.insert(s.who, u);
                }
                all.push(Event { owner: owner.clone(), repo: shown.clone(), number: 0, pull: false, title: shown.clone(), what: "starred", by: s.who, time: s.time, text: String::new(), why: "yours" });
            }
        }
        all.extend(events_of(&owner, &shown, &h.fold, &me, local.writer(), f.watch, &f.threads));
        // (another member's are the site's: asked only where they are heard)
        if h.mine || matches!(f.watch, Watch::All | Watch::Custom(_)) {
            all.extend(published(c, local, &f, &h, &shown).into_iter().filter(|e| e.by != me));
        }
    }
    all.sort_by_key(|e| std::cmp::Reverse(e.time));
    // the runs that failed, the moment they did (this device sends the jobs)
    let mut failed = crate::dispatch::Queue::at(&local.dir).runs().notices();
    failed.retain(|f| {
        let w = said_of(local, &kept, &own, &local.username, &f.repo).watch.unwrap_or(Watch::All);
        w == Watch::Participating || w.hears(RUNS)
    });
    let unread = all.iter().filter(|e| e.time > kept.read).count() + failed.iter().filter(|f| f.at > kept.read).count();
    all.truncate(most);
    let who = |k: &Key| by_names.get(k).cloned().unwrap_or_else(|| format!("member {}", &crate::record::hex(k)[..8]));
    let mut items: Vec<Value> = failed
        .iter()
        .map(|f| json!({
            "owner": local.username, "repo": f.repo, "number": 0, "pull": false, "title": f.workflow,
            "what": "ci failed", "by": "CI", "time": f.at, "text": format!("failed: {}", f.job), "why": "yours",
            "unread": f.at > kept.read, "commit": f.commit,
        }))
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

/// The answers of `list` in several places as one, newest first
pub fn together(answers: Vec<Value>, most: usize) -> Value {
    let unread: u64 = answers.iter().filter_map(|a| a["unread"].as_u64()).sum();
    let mut items: Vec<Value> = answers.into_iter().flat_map(|mut a| a["items"].as_array_mut().map(std::mem::take).unwrap_or_default()).collect();
    items.sort_by_key(|i| std::cmp::Reverse(i["time"].as_u64()));
    items.truncate(most);
    json!({ "unread": unread, "items": items })
}

/// Everything up to `upto` read
pub fn read_up_to(local: &Local, upto: u64) -> Result<(), String> {
    change(local, |k| {
        let newer = upto > k.read;
        k.read = upto.max(k.read);
        newer
    })
}

/// How a repository is watched, or one of its threads: as the member set it
/// or by default
pub fn level(c: &dyn Storage, local: &Local, owner: &str, repo: &str, number: Option<u64>) -> Value {
    let place = key_of(owner, repo);
    let own = if local.theirs.is_some() { BTreeMap::new() } else { BTreeMap::from([(place.clone(), heard::of(c, &place))]) };
    let said = said_of(local, &Kept::load(local), &own, owner, repo);
    let watch = said.watch.unwrap_or(usual(local, owner));
    let thread = number.map(|n| said.threads.get(&n).map_or("usual", |follow| if *follow { "follow" } else { "mute" }));
    json!({ "level": watch, "thread": thread })
}

/// Said by the member in their own files `c`: a repository's level, or a
/// thread's ("follow", "mute", "usual")
pub fn choose(c: &mut dyn Storage, place: &str, number: Option<u64>, level: &str) -> Result<(), String> {
    match (number, level) {
        (None, w) => heard::watch(c, place, Watch::try_from(w.to_string())?),
        (Some(n), "follow") => heard::thread(c, place, n, Some(true)),
        (Some(n), "mute") => heard::thread(c, place, n, Some(false)),
        (Some(n), "usual") => heard::thread(c, place, n, None),
        _ => Err("follow or mute a thread, or usual".into()),
    }
}

/// A repository of this space has a new name: what was said of it goes along
pub fn renamed(c: &mut dyn Storage, local: &Local, from: &str, to: &str) -> Result<(), String> {
    let (from, to) = (key_of(&local.username, from), key_of(&local.username, to));
    if from == to {
        return Ok(());
    }
    change(local, |k| match k.watch.remove(&from) {
        Some(w) => {
            k.watch.insert(to.clone(), w);
            true
        }
        None => false,
    })?;
    // (an organisation's is kept by its id, which stays)
    if local.theirs.is_some() { Ok(()) } else { heard::renamed(c, &from, &to) }
}

/// A repository of this space is gone, and what was said of it
pub fn forget(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<(), String> {
    let place = key_of(&local.username, repo);
    change(local, |k| k.watch.remove(&place).is_some())?;
    if local.theirs.is_some() { Ok(()) } else { heard::forget(c, &place) }
}

pub fn stars_told(local: &Local) -> bool {
    Kept::load(local).stars
}

pub fn set_stars(local: &Local, on: bool) -> Result<(), String> {
    let mut k = Kept::load(local);
    k.stars = on;
    k.save(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_to_watch_is_one_word() {
        for w in ["all", "participating", "ignore", "custom", "custom-issues-runs", "custom-issues-pulls-releases-pushes-runs"] {
            assert_eq!(Watch::of(w).map(|x| x.word()).as_deref(), Some(w));
        }
        for w in ["", "everything", "custom-", "custom-stars", "issues"] {
            assert_eq!(Watch::of(w), None, "{w}");
        }
    }

    #[test]
    fn a_mention_is_a_word() {
        assert!(mentions("thanks @ann!", "ann"));
        assert!(mentions("@ann", "ann"));
        assert!(!mentions("@anna look", "ann"));
        assert!(!mentions("mail@ann.org", "ann"));
        assert!(!mentions("@ann-b", "ann"));
    }
}

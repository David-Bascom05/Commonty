// Issues and pull requests in the app (git.md, Collaboration and Pages): the
// window's `git` command reads and writes them through here. A repository's
// records are its owner's (their own storage, or every box for a public one)
// and, for a public one, other members' as the site serves them, every one
// checked on this device; writes are sealed with this device's key and kept
// where they count against their writer.

use crate::app::Local;
use crate::gitcli::Git;
use crate::record::{hex, unhex32, Key};
use crate::repo::{self, Fresh, Loaded};
use crate::storage::Storage;
use crate::talk::{self, Place};
use commonty_git_core::collab::{self, Body, Field, Fold, Kind, Method, Rec, Ref, Rung, Set, Verdict};
use commonty_storage::keys::Signers;
use serde_json::{json, Value};
use std::collections::BTreeMap;

// a repository's records, as this device holds and checks them
pub struct Held {
    pub mine: bool,
    pub owner: Key,
    pub rid: [u8; 16],
    pub public: bool,
    pub recs: Vec<Rec>,
    pub fold: Fold,
    pub acc: collab::Access,
    pub served: Vec<(Vec<u8>, Signers)>,
    // whether the owner's key is the one the names log gives the owner's
    // username, and the repository's signed record is theirs: when not, no
    // key has the Owner rung here and nothing is written to it
    pub verified: bool,
}

impl Held {
    pub fn writable(&self) -> Result<(), String> {
        if self.mine || self.verified {
            Ok(())
        } else {
            Err("this repository's owner could not be checked, so nothing is written to it".into())
        }
    }
}

/// Usernames and the keys their repositories are owned by (the storage key
/// the names log gives a member), as the app checks the names log
pub trait Names {
    fn key_of(&self, username: &str) -> Option<Key>;
    fn name_of(&self, key: &Key) -> Option<String>;
}

pub fn site_get(site: &str, path: &str) -> Result<Value, String> {
    let url = format!("{site}/api/v1/{path}");
    crate::may_reach(&url)?;
    let mut r = ureq::get(&url).call().map_err(|e| e.to_string())?;
    let body = r.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|_| "the site answered something else".to_string())
}

// The records of `owner`/`repo`; `create` makes a repository id for the
// member's own repository when it has none yet (its first issue)
pub fn held(c: &mut dyn Storage, local: &Local, owner: &str, repo: &str, create: bool) -> Result<Option<Held>, String> {
    let mine = owner == local.username;
    if mine {
        let (meta, public) = repo::locate(c, repo);
        let (_, m) = meta.ok_or("no such repository")?;
        let rid = match m.rid {
            Some(r) => r,
            None if create => {
                let fresh = Fresh::sync(c, crate::device::Settings::seen(&local.dir, repo)?);
                talk::ensure_rid(c, repo, &fresh)?
            }
            None => return Ok(None),
        };
        let served = match (&local.site, public) {
            (Some(site), true) => talk::fetch(site, owner, repo).unwrap_or_default(),
            _ => vec![],
        };
        let me = c.owner();
        let signers = c.signers();
        let recs = talk::load(repo::area(c, repo, public).as_mut(), &me, &rid, &signers, &served, local.names_key.as_ref());
        let acc = talk::access(&me, public);
        let fold = collab::fold(&acc, &recs);
        return Ok(Some(Held { mine, owner: me, rid, public, recs, fold, acc, served, verified: true }));
    }
    // someone else's public repository: what the site serves, checked here.
    // The site's word for whose it is counts for nothing: the key comes
    // from the names log, and the repository's signed record must be that
    // key's, for this name and this id
    let site = local.site.as_ref().ok_or("this app knows no git site")?;
    let list = site_get(site, &format!("repos/{owner}/{repo}/talk"))?;
    let Some(rid) = list["rid"].as_str().and_then(unhex16) else {
        return Ok(None);
    };
    let named = local.names.as_ref().and_then(|n| n.key_of(owner));
    let verified = match named {
        Some(k) => list["owner"].as_str().and_then(unhex32) == Some(k) && meta_ok(site, owner, repo, &k, &rid, list["meta"].as_str()),
        None => false,
    };
    // the owner's own batches (which leave their writer out) are read as the
    // named key's, so another key's never pass as theirs; with no name known,
    // as no one's. The Owner rung only once the repository checked out
    let owner_key = named.unwrap_or([0; 32]);
    let served = talk::fetch_with_owner(site, owner, repo, &owner_key)?;
    let none = Signers { owner: [0; 32], root: None, devices: vec![] };
    let mut empty = crate::area::Public::at(vec![], "none/");
    let recs = talk::load(&mut empty, &owner_key, &rid, &none, &served, local.names_key.as_ref());
    let acc = if verified { talk::access(&owner_key, true) } else { collab::Access { public: true, ..Default::default() } };
    let fold = collab::fold(&acc, &recs);
    Ok(Some(Held { mine, owner: owner_key, rid, public: true, recs, fold, acc, served, verified }))
}

fn unhex16(r: &str) -> Option<[u8; 16]> {
    (r.len() == 32).then_some(())?;
    let v = (0..16).map(|i| u8::from_str_radix(r.get(2 * i..2 * i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()?;
    v.try_into().ok()
}

// The repository's record as the site serves it: signed by a device of
// `owner`'s account (its chain from the site, checked whole), for this
// username, repository and id, and public
fn meta_ok(site: &str, username: &str, repo: &str, owner: &Key, rid: &[u8; 16], meta: Option<&str>) -> bool {
    let Some(bytes) = meta.and_then(|m| (m.len() % 2 == 0).then(|| (0..m.len() / 2).map(|i| u8::from_str_radix(m.get(2 * i..2 * i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()).flatten()) else {
        return false;
    };
    let Some(m) = crate::record::Meta::decode(&bytes) else { return false };
    let Ok(raw) = site_bytes(site, &format!("repos/{username}/{repo}/account/{}", hex(owner))) else { return false };
    let Some(a) = commonty_storage::account::Account::decode(&raw).ok().filter(|a| a.owner == *owner && a.valid()) else { return false };
    m.valid(owner, repo, &a.signers()) && m.username == username && m.public && m.rid == Some(*rid)
}

fn site_bytes(site: &str, path: &str) -> Result<Vec<u8>, String> {
    let url = format!("{site}/api/v1/{path}");
    crate::may_reach(&url)?;
    let mut r = ureq::get(&url).call().map_err(|e| e.to_string())?;
    r.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| e.to_string())
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn state_name(t: &collab::Thread) -> &'static str {
    if t.merged.is_some() {
        "merged"
    } else if t.state == 0 {
        "open"
    } else {
        "closed"
    }
}

// people are shown by the username the names log gives their key, when the
// app knows it, else by a short form of the key
fn who(names: &BTreeMap<Key, String>, k: &Key) -> String {
    names.get(k).cloned().unwrap_or_else(|| format!("member {}", &hex(k)[..8]))
}

pub fn summary(t: &collab::Thread, names: &BTreeMap<Key, String>) -> Value {
    json!({
        "number": t.number,
        "kind": if t.kind == Kind::Pull { "pull" } else { "issue" },
        "title": text(&t.title),
        "state": state_name(t),
        "draft": t.draft,
        "author": who(names, &t.author),
        "created": t.time,
        "updated": t.updated,
        "comments": t.comments.iter().filter(|c| c.hidden != 2).count(),
        "labels": t.labels.iter().map(|l| text(l)).collect::<Vec<_>>(),
        "base": text(&t.base),
        "head": t.head.as_ref().map(|h| text(&h.branch)),
        // a fork's pull request: the fork, "owner/repo"
        "headRepo": t.head.as_ref().and_then(|h| h.fork.as_ref()).map(|(k, r)| format!("{}/{}", who(names, k), text(r))),
        "locked": t.locked != 0,
    })
}

/// A search of a list (git.md, Programs): every word in the title, the text
/// or a comment, `label:name` and `author:name` as named (quotes keep spaces
/// together: `label:"good first"`). Case is not looked at
pub fn found(t: &collab::Thread, q: &str, names: &BTreeMap<Key, String>) -> bool {
    let mut terms = Vec::new();
    let mut term = String::new();
    let mut quoted = false;
    for c in q.chars().chain(std::iter::once(' ')) {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !term.is_empty() {
                    terms.push(std::mem::take(&mut term).to_lowercase());
                }
            }
            c => term.push(c),
        }
    }
    let low = |b: &[u8]| text(b).to_lowercase();
    terms.iter().all(|term| {
        if let Some(l) = term.strip_prefix("label:") {
            t.labels.iter().any(|x| low(x) == l)
        } else if let Some(a) = term.strip_prefix("author:") {
            who(names, &t.author).to_lowercase() == a
        } else {
            low(&t.title).contains(term.as_str())
                || low(&t.body).contains(term.as_str())
                || t.comments.iter().any(|c| c.hidden == 0 && low(&c.text).contains(term.as_str()))
        }
    })
}

/// The issues and pull requests that changed after `since` (seconds), oldest
/// change first, and `now` to ask from next time. The times are the writers'
/// own, so a program asks from a little before the last `now`
pub fn changes(h: &Held, since: u64, now: u64, names: &BTreeMap<Key, String>) -> Value {
    let mut ts: Vec<&collab::Thread> = h.fold.threads.iter().filter(|t| t.hidden != 2 && t.updated > since).collect();
    ts.sort_by_key(|t| (t.updated, t.number));
    json!({ "now": now, "verified": h.verified, "items": ts.iter().map(|t| summary(t, names)).collect::<Vec<_>>() })
}

// the list: newest first; `kind` "issue" or "pull", `state` "open" or "closed"
pub fn list(h: &Held, kind: &str, state: &str, q: &str, names: &BTreeMap<Key, String>) -> Value {
    let mut ts: Vec<&collab::Thread> = h
        .fold
        .threads
        .iter()
        .filter(|t| t.hidden != 2)
        .filter(|t| (kind == "pull") == (t.kind == Kind::Pull))
        .filter(|t| found(t, q, names))
        .collect();
    let open = ts.iter().filter(|t| t.state == 0 && t.merged.is_none()).count();
    let closed = ts.len() - open;
    ts.retain(|t| (state == "open") == (t.state == 0 && t.merged.is_none()));
    ts.sort_by_key(|t| std::cmp::Reverse(t.number));
    json!({ "open": open, "closed": closed, "verified": h.verified, "items": ts.iter().map(|t| summary(t, names)).collect::<Vec<_>>() })
}

fn comment_json(c: &collab::Comment, names: &BTreeMap<Key, String>) -> Value {
    json!({
        "id": hex(&collab::key_of(&c.at)),
        "author": who(names, &c.author),
        "time": c.time,
        "text": if c.hidden == 2 { String::new() } else { text(&c.text) },
        "edited": c.edited,
        "hidden": c.hidden,
        "resolved": c.resolved,
        "line": c.line.as_ref().map(|(rev, at, reply)| json!({
            "rev": rev,
            "path": at.as_ref().map(|p| text(&p.path)),
            "line": at.as_ref().map(|p| p.line),
            "reply": reply.map(|r| hex(&collab::key_of(&r))),
        })),
        "reactions": c.reactions.iter().map(|(e, w)| json!({ "kind": e, "count": w.len() })).collect::<Vec<_>>(),
    })
}

// One issue or pull request, with what the page shows of it: the
// conversation in order, and for a pull request its revisions, reviews,
// checks, what merging needs and its stack
#[allow(clippy::too_many_arguments)]
pub fn thread(c: &mut dyn Storage, local: &Local, h: &Held, repo: &str, number: u64, names: &BTreeMap<Key, String>) -> Result<Value, String> {
    let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such issue or pull request")?;
    if t.hidden == 2 {
        return Err("deleted".into());
    }
    let me = c.owner();
    let mut v = summary(t, names);
    v["body"] = json!(text(&t.body));
    v["edited"] = json!(t.edited);
    v["mine"] = json!(t.author == me);
    v["canManage"] = json!(h.mine);
    v["verified"] = json!(h.verified);
    v["assignees"] = json!(t.assignees.iter().map(|k| who(names, k)).collect::<Vec<_>>());
    v["milestone"] = json!(text(&t.milestone));
    v["comments"] = json!(t.comments.iter().map(|c| comment_json(c, names)).collect::<Vec<_>>());
    if t.kind == Kind::Pull {
        let last = t.revisions.last();
        v["revisions"] = json!(t.revisions.iter().map(|r| json!({ "n": r.n, "head": hex(&r.head), "base": hex(&r.base), "time": r.time, "by": who(names, &r.author) })).collect::<Vec<_>>());
        v["reviews"] = json!(t
            .reviews
            .iter()
            .map(|r| json!({
                "id": hex(&collab::key_of(&r.at)),
                "author": who(names, &r.author),
                "time": r.time,
                "verdict": match r.verdict { Verdict::Approve => "approve", Verdict::Changes => "changes", Verdict::Comment => "comment" },
                "text": text(&r.text),
                "rev": r.rev,
                "current": last.is_some_and(|l| t.revisions.iter().find(|x| x.n == r.rev).is_some_and(|x| x.patch == l.patch)),
                "dismissed": r.dismissed.as_ref().map(|d| text(d)),
            }))
            .collect::<Vec<_>>());
        v["queued"] = json!(t.queued.as_ref().map(|(head, since)| json!({ "head": hex(head), "since": since })));
        v["merged"] = json!(t.merged.as_ref().map(|m| json!({ "by": who(names, &m.by), "time": m.time, "commit": hex(&m.commit) })));
        if let Some(l) = last {
            v["checks"] = json!(checks_for(c, h, repo, &hex(&l.head)));
        }
        // what merging needs, judged as the push will be
        if h.mine && t.merged.is_none() && t.state == 0 {
            v["merge"] = merge_needs(c, local, h, repo, t).unwrap_or_else(|e| json!({ "ready": false, "why": [e] }));
        }
        let prs = stack_prs(c, local, h, repo);
        v["stack"] = json!(commonty_git_core::stack::stack(&prs, number));
        v["below"] = json!(prs.iter().find(|p| p.number == number).and_then(|p| commonty_git_core::stack::below(&prs, p)));
    }
    Ok(v)
}

// the CI check records kept for a commit (docs/design/ci.md, Checks): the
// newest attempt of each job, by its run's numbers
fn checks_for(c: &mut dyn Storage, h: &Held, repo: &str, commit: &str) -> Value {
    if !h.mine {
        return json!([]);
    }
    let all = crate::checks::list(c, repo).unwrap_or_default();
    let mut newest: BTreeMap<(String, String), &commonty_ci_workflow::checks::Check> = BTreeMap::new();
    for k in all.iter().filter(|k| k.assignment.commit == commit) {
        let key = (k.assignment.workflow.clone(), k.assignment.name.clone());
        let newer = newest.get(&key).is_none_or(|o| (k.assignment.run_id, k.assignment.attempt) > (o.assignment.run_id, o.assignment.attempt));
        if newer {
            newest.insert(key, k);
        }
    }
    json!(newest
        .values()
        .map(|k| json!({ "name": k.assignment.name, "workflow": k.assignment.workflow, "conclusion": serde_json::to_value(k.conclusion).unwrap_or(Value::Null) }))
        .collect::<Vec<_>>())
}

fn stack_prs(c: &mut dyn Storage, local: &Local, h: &Held, repo: &str) -> Vec<commonty_git_core::stack::Pr> {
    let targets: BTreeMap<String, String> = if h.mine { local.fill(c, repo).map(|(l, _)| l.listing().into_iter().collect()).unwrap_or_default() } else { BTreeMap::new() };
    let default = repo::locate(c, repo).0.map(|(_, m)| m.default_branch).unwrap_or_else(|| "main".into());
    h.fold
        .threads
        .iter()
        .filter(|t| t.kind == Kind::Pull && t.state == 0 && t.merged.is_none())
        .map(|t| {
            let head = t.head.as_ref().filter(|x| x.fork.is_none()).map(|x| x.branch.clone());
            let ok = head.as_ref().is_some_and(|b| {
                let name = format!("refs/heads/{}", text(b));
                commonty_git_core::stack::head_ok(b, &t.base, default.as_bytes(), !h.mine || targets.contains_key(&name), false, t.author == h.owner || h.acc.rung(&t.author) >= Rung::Write)
            });
            commonty_git_core::stack::Pr { number: t.number, base: t.base.clone(), head, head_ok: ok }
        })
        .collect()
}

fn merge_needs(c: &mut dyn Storage, local: &Local, h: &Held, repo: &str, t: &collab::Thread) -> Result<Value, String> {
    let (l, _) = local.fill(c, repo)?;
    let git = Git::at(&local.bare(repo));
    let head = t.head.as_ref().ok_or("not a pull request")?;
    let base_ref = format!("refs/heads/{}", text(&t.base));
    let base_tip = l.target(&base_ref).ok_or("its base branch is gone")?;
    let head_tip = match head.fork {
        Some(_) => fork_tip(local, &git, head, t.number)?,
        None => l.target(&format!("refs/heads/{}", text(&head.branch))).ok_or("its branch is gone")?,
    };
    if head.fork.is_some() && t.revisions.last().is_none_or(|r| hex(&r.head) != head_tip) {
        return Ok(json!({ "ready": false, "why": ["The fork's branch moved since its last revision: its author's app records the new one"] }));
    }
    let (merged, conflict) = merge_commit(&git, &base_tip, &head_tip, Method::Merge, "probe", &local.username)?;
    let mut why = Vec::new();
    if conflict {
        why.push("This branch has conflicts with its base".to_string());
    }
    let recs = &h.recs;
    let rules = crate::protect::rules_of(&h.acc, recs, &h.fold);
    let default = l.meta.as_ref().map(|(_, m)| m.default_branch.clone()).unwrap_or_else(|| "main".into());
    if let Some(m) = merged {
        let sets = rules.by(&rules.named()).unwrap_or_default();
        // who owns the runners of the head's checks, asked of the controller
        // for this author and kept beside the checks (the rule "a machine the
        // author doesn't own"); unanswered, that rule stays unmet
        if let Err(e) = crate::checks::ask_owners(c, repo, &head_tip, &crate::record::hex(&t.author)) {
            eprintln!("git: who owns the runners not asked: {e}");
        }
        let public = repo::locate(c, repo).1;
        let signers = c.signers();
        let held = crate::checks::Held::from_area(repo::area(c, repo, public).as_mut(), &signers, format!("{}/{repo}", local.username));
        let pull = crate::protect::pull_of(&l, &git, &rules, &h.fold, &h.acc, t.number, &h.owner, Some(&base_tip), Some(&m), &default, &held);
        match crate::protect::judge(&git, &sets, &base_ref, &default, Some(&base_tip), Some(&m), false, h.owner, Rung::Owner, pull, &|_| None) {
            Ok(j) => {
                for b in j.broken.iter().filter(|b| b.bypassed) {
                    why.push(format!("Bypassing: {} ({})", commonty_git_core::protect::rule_name(b.rule), b.why));
                }
                return Ok(json!({ "ready": !conflict, "why": why, "bypass": !j.bypassed.is_empty() }));
            }
            Err(e) => {
                why.extend(e.lines().skip(1).map(|x| x.trim().to_string()));
            }
        }
    }
    Ok(json!({ "ready": false, "why": why }))
}

// The commit merging `head` into `base` makes, by `method`, written into the
// repository; None and true when they conflict
pub fn merge_commit(git: &Git, base: &str, head: &str, method: Method, title: &str, username: &str) -> Result<(Option<String>, bool), String> {
    let ident = |cmd: &mut std::process::Command| {
        cmd.env("GIT_AUTHOR_NAME", username)
            .env("GIT_AUTHOR_EMAIL", format!("{username}@users.commonty.org"))
            .env("GIT_COMMITTER_NAME", username)
            .env("GIT_COMMITTER_EMAIL", format!("{username}@users.commonty.org"));
    };
    let tree_of = |onto: &str, theirs: &str| -> Result<Option<String>, String> {
        let mut cmd = git.cmd();
        cmd.args(["merge-tree", "--write-tree"]);
        cmd.args([onto, theirs]);
        let o = cmd.output().map_err(|e| format!("git: {e}"))?;
        let first = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().to_string();
        match o.status.code() {
            Some(0) => Ok(Some(first)),
            Some(1) => Ok(None),
            _ => Err(format!("git merge-tree: {}", String::from_utf8_lossy(&o.stderr).trim())),
        }
    };
    let commit = |tree: &str, parents: &[&str], msg: &str| -> Result<String, String> {
        let mut cmd = git.cmd();
        cmd.args(["commit-tree", tree]);
        for p in parents {
            cmd.args(["-p", p]);
        }
        cmd.args(["-m", msg]);
        ident(&mut cmd);
        let o = cmd.output().map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!("git commit-tree: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    match method {
        Method::Merge => match tree_of(base, head)? {
            Some(t) => Ok((Some(commit(&t, &[base, head], title)?), false)),
            None => Ok((None, true)),
        },
        Method::Squash => match tree_of(base, head)? {
            Some(t) => Ok((Some(commit(&t, &[base], title)?), false)),
            None => Ok((None, true)),
        },
        Method::Rebase => {
            let replayed = replay(git, base, head, &[base.to_string()], username)?;
            Ok(match replayed {
                Some(tip) => (Some(tip), false),
                None => (None, true),
            })
        }
    }
}

// `head`'s commits reachable from none of `not`, one by one onto `onto`, each
// keeping its author and date; None when one does not apply
pub fn replay(git: &Git, onto: &str, head: &str, not: &[String], username: &str) -> Result<Option<String>, String> {
    let mut list = git.cmd();
    list.args(["rev-list", "--reverse", "--no-merges", head, "--not"]).args(not);
    let list = list.output().map_err(|e| e.to_string())?;
    if !list.status.success() {
        return Err(format!("git rev-list: {}", String::from_utf8_lossy(&list.stderr).trim()));
    }
    let line = |args: &[&str]| -> Result<String, String> {
        let o = git.cmd().args(args).output().map_err(|e| format!("git: {e}"))?;
        Ok(String::from_utf8_lossy(&o.stdout).trim_end().to_string())
    };
    let mut onto = onto.to_string();
    for c in String::from_utf8_lossy(&list.stdout).lines() {
        let parent = line(&["rev-parse", &format!("{c}^")])?;
        let o = git.cmd().args(["merge-tree", "--write-tree", &format!("--merge-base={parent}"), &onto, c]).output().map_err(|e| format!("git: {e}"))?;
        let tree = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().to_string();
        match o.status.code() {
            Some(0) => {}
            Some(1) => return Ok(None),
            _ => return Err(format!("git merge-tree: {}", String::from_utf8_lossy(&o.stderr).trim())),
        }
        let msg = line(&["show", "-s", "--format=%B", c])?;
        let author = line(&["show", "-s", "--format=%an%x00%ae%x00%ad", c])?;
        let mut cmd = git.cmd();
        cmd.args(["commit-tree", &tree, "-p", &onto, "-m", &msg]);
        cmd.env("GIT_COMMITTER_NAME", username).env("GIT_COMMITTER_EMAIL", format!("{username}@users.commonty.org"));
        match author.split('\0').collect::<Vec<_>>()[..] {
            [n, e, d] => cmd.env("GIT_AUTHOR_NAME", n).env("GIT_AUTHOR_EMAIL", e).env("GIT_AUTHOR_DATE", d),
            _ => return Err(format!("git show {c}: no author")),
        };
        let o = cmd.output().map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!("git commit-tree: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        onto = String::from_utf8_lossy(&o.stdout).trim().to_string();
    }
    Ok(Some(onto))
}

// Stacked pull requests moved onto the one below (git.md, Pull requests):
// `number`, if the branch it is based on moved, then each above it, bottom
// up. Each one's branch is rewritten and a new revision recorded; one that
// does not apply is left, with those above it
pub fn restack(c: &mut dyn Storage, local: &Local, repo: &str, number: u64) -> Result<Value, String> {
    let me = local.username.clone();
    let h = held(c, local, &me, repo, false)?.ok_or("no such pull request")?;
    let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
    if t.kind != Kind::Pull {
        return Err("not a pull request".into());
    }
    let prs = stack_prs(c, local, &h, repo);
    let order: Vec<u64> = std::iter::once(number).chain(commonty_git_core::stack::to_rebase(&prs, number)).collect();
    let (mut rebased, mut left) = (Vec::new(), Vec::new());
    let mut stuck: std::collections::BTreeSet<Vec<u8>> = Default::default();
    for n in order {
        let h = held(c, local, &me, repo, false)?.ok_or("no such pull request")?;
        let Some(t) = h.fold.threads.iter().find(|t| t.number == n) else { continue };
        let Some(head) = t.head.as_ref() else { continue };
        if t.state != 0 || t.merged.is_some() || head.fork.is_some() {
            continue;
        }
        let branch = text(&head.branch);
        let mut leave = |why: &str, stuck: &mut std::collections::BTreeSet<Vec<u8>>| {
            stuck.insert(head.branch.clone());
            left.push(json!({ "number": n, "why": why }));
        };
        if stuck.contains(&t.base) {
            leave("the one below it was left", &mut stuck);
            continue;
        }
        // only a branch others may stack on is rewritten: never the default
        // branch, a protected one, or one its author may not write
        if !prs.iter().any(|p| p.number == n && p.head_ok) {
            leave("its branch is not one a restack rewrites", &mut stuck);
            continue;
        }
        let (l, _) = local.fill(c, repo)?;
        let git = Git::at(&local.bare(repo));
        let dst = format!("refs/heads/{branch}");
        let (Some(tip), Some(base)) = (l.target(&dst), l.target(&format!("refs/heads/{}", text(&t.base)))) else {
            leave("a branch of it is gone", &mut stuck);
            continue;
        };
        if git.is_ancestor(&base, &tip)? {
            continue;
        }
        // the commits it was opened and revised on are not its own
        let mut not = vec![base.clone()];
        not.extend(t.revisions.iter().map(|r| hex(&r.base)).filter(|b| git.has(b) && *b != tip));
        let merges = git.cmd().args(["rev-list", "--count", "--merges", &tip, "--not"]).args(&not).output().map_err(|e| e.to_string())?;
        if String::from_utf8_lossy(&merges.stdout).trim() != "0" {
            leave("it has merge commits of its own: rebase it yourself", &mut stuck);
            continue;
        }
        let Some(new) = replay(&git, &base, &tip, &not, &me)? else {
            leave("it conflicts with its base: rebase it yourself", &mut stuck);
            continue;
        };
        let listed: BTreeMap<String, String> = l.listing().into_iter().collect();
        let fresh = Fresh::sync(c, crate::device::Settings::seen(&local.dir, repo)?);
        let updates = [repo::Update { src: Some(new.clone()), dst: dst.clone(), force: true }];
        let (answers, _) = repo::push(c, &git, repo, &me, &updates, &listed, &fresh, &local.kept(repo), &|d, _| d == dst);
        if let Some(e) = answers.into_iter().find_map(|(_, a)| a.err()) {
            leave(&e, &mut stuck);
            continue;
        }
        revise(c, local, &h, repo, n)?;
        rebased.push(json!({ "number": n, "branch": branch, "was": tip, "now": new }));
    }
    Ok(json!({ "rebased": rebased, "left": left }))
}

// the change a revision is, as git patch-id gives it: the same however
// rebased, while nothing in it changed
pub fn patch_id(git: &Git, base: &str, head: &str) -> Result<Vec<u8>, String> {
    let diff = git.cmd().args(["diff", "--no-color", "--no-ext-diff", &format!("{base}...{head}")]).output().map_err(|e| e.to_string())?;
    let mut p = git.cmd().args(["patch-id", "--stable"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    {
        use std::io::Write;
        p.stdin.take().ok_or("git patch-id")?.write_all(&diff.stdout).map_err(|e| e.to_string())?;
    }
    let o = p.wait_with_output().map_err(|e| e.to_string())?;
    let first = String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap_or("").to_string();
    let bytes = if first.len() == 40 { first } else { "0".repeat(40) };
    Ok((0..20).map(|i| u8::from_str_radix(&bytes[2 * i..2 * i + 2], 16).unwrap_or(0)).collect())
}

fn oid_bytes(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()
}

// a batch of the member's records, sealed and stored where it belongs
pub fn write(c: &mut dyn Storage, h: &Held, repo: &str, records: &[Body]) -> Result<(), String> {
    write_at(c, h, repo, records, repo::now())
}

// as `write`, the batch dated `time`
pub(crate) fn write_at(c: &mut dyn Storage, h: &Held, repo: &str, records: &[Body], time: u64) -> Result<(), String> {
    h.writable()?;
    let me = c.owner();
    let key = c.device_key();
    let place = if h.mine { Place::Own { public: h.public } } else { Place::Theirs { owner: h.owner } };
    let b = talk::seal(&h.rid, &me, h.mine, key.as_ref(), time, None, records)?;
    talk::store(c, repo, &place, &b)?;
    Ok(())
}

fn reg_next(h: &Held, thread: u64, field: Field, key: &[u8], scope: Option<Key>) -> Result<u64, String> {
    let reg = collab::Reg { thread, field: field as u8, key: key.to_vec(), scope };
    collab::next_seq(&h.fold, &reg).ok_or_else(|| "that value cannot change any more".to_string())
}

pub fn set(h: &Held, thread: u64, field: Field, key: Vec<u8>, value: Vec<u8>, me: &Key) -> Result<Body, String> {
    let scope = field.per_author().then_some(*me);
    let seq = reg_next(h, thread, field, &key, scope)?;
    let b = Body::Set(Set { thread, field, key, seq, value });
    if !b.shape_ok() {
        return Err("that value is not one this field takes".into());
    }
    Ok(b)
}

// A branch of a public repository as the site serves it now, fetched into
// the copy `git` (as `into`): the commit it is at
pub fn fetch_branch(local: &Local, git: &Git, owner: &str, repo: &str, branch: &str, into: &str) -> Result<String, String> {
    let site = local.site.as_ref().ok_or("this app knows no git site")?;
    let url = format!("{site}/{owner}/{repo}.git");
    let o = git.cmd().args(["fetch", "--quiet", "--no-tags", &url, &format!("+refs/heads/{branch}:{into}")]).output().map_err(|e| format!("git: {e}"))?;
    if !o.status.success() {
        return Err(format!("{owner}/{repo}'s {branch} did not come: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    let r = git.cmd().args(["rev-parse", "--verify", "--quiet", into]).output().map_err(|e| format!("git: {e}"))?;
    let id = String::from_utf8_lossy(&r.stdout).trim().to_string();
    if !r.status.success() || id.len() < 40 {
        return Err(format!("{owner}/{repo}'s {branch} is not there"));
    }
    Ok(id)
}

// Where a fork's pull request is now: the fork's branch, fetched from the
// site into this copy as refs/pull/<n>/head. The fork's owner is the one the
// names log gives its key
fn fork_tip(local: &Local, git: &Git, head: &collab::Head, number: u64) -> Result<String, String> {
    let (key, repo) = head.fork.as_ref().ok_or("not a fork's pull request")?;
    let who = local.names.as_ref().and_then(|n| n.name_of(key)).ok_or("the fork's owner is not in the names log")?;
    fetch_branch(local, git, &who, &text(repo), &text(&head.branch), &format!("refs/pull/{number}/head"))
}

// A new revision of a pull request whose branch moved: written by its
// author or someone with Write, so reviews name what they saw
pub fn revise(c: &mut dyn Storage, local: &Local, h: &Held, repo: &str, number: u64) -> Result<bool, String> {
    let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
    let head = t.head.as_ref().ok_or("not a pull request")?;
    if head.fork.is_some() {
        return revise_fork(c, local, h, repo, number);
    }
    if !(h.mine || t.author == c.owner()) {
        return Ok(false);
    }
    let (l, _) = local.fill(c, repo)?;
    let git = Git::at(&local.bare(repo));
    let Some(tip) = l.target(&format!("refs/heads/{}", text(&head.branch))) else { return Ok(false) };
    let Some(base) = l.target(&format!("refs/heads/{}", text(&t.base))) else { return Ok(false) };
    if t.revisions.last().is_some_and(|r| hex(&r.head) == tip) {
        return Ok(false);
    }
    let n = t.revisions.len() as u64 + 1;
    let patch = patch_id(&git, &base, &tip)?;
    write(c, h, repo, &[Body::Revision { thread: number, n, head: oid_bytes(&tip), base: oid_bytes(&base), patch }])?;
    Ok(true)
}

// A fork's pull request whose branch moved, revised by its author: the
// fork is theirs, here; the base is the original's as the site serves it
fn revise_fork(c: &mut dyn Storage, local: &Local, h: &Held, repo: &str, number: u64) -> Result<bool, String> {
    let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
    let head = t.head.as_ref().ok_or("not a pull request")?;
    let Some((key, fork)) = &head.fork else { return Ok(false) };
    if t.author != c.owner() || *key != c.owner() {
        return Ok(false);
    }
    let fork = text(fork);
    let (l, _) = local.fill(c, &fork)?;
    let Some(tip) = l.target(&format!("refs/heads/{}", text(&head.branch))) else { return Ok(false) };
    if t.revisions.last().is_some_and(|r| hex(&r.head) == tip) {
        return Ok(false);
    }
    let owner = local.names.as_ref().and_then(|n| n.name_of(&h.owner)).ok_or("the original's owner is not in the names log")?;
    let git = Git::at(&local.bare(&fork));
    let base = fetch_branch(local, &git, &owner, repo, &text(&t.base), "refs/forking/base")?;
    let patch = patch_id(&git, &base, &tip)?;
    let n = t.revisions.len() as u64 + 1;
    write(c, h, repo, &[Body::Revision { thread: number, n, head: oid_bytes(&tip), base: oid_bytes(&base), patch }])?;
    Ok(true)
}

// Merging, on this device: the commit made by the method, pushed to the base
// as any push is (judged by branch protection with the pull request's facts),
// then the merge recorded; pull requests stacked on it move to its base
pub fn merge(c: &mut dyn Storage, local: &Local, h: &Held, repo: &str, number: u64, method: Method) -> Result<Value, String> {
    if !h.mine {
        return Err("only the repository's owner merges, for now".into());
    }
    let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?.clone();
    if t.kind != Kind::Pull || t.merged.is_some() || t.state != 0 {
        return Err("not an open pull request".into());
    }
    let head = t.head.clone().ok_or("not a pull request")?;
    let prs = stack_prs(c, local, h, repo);
    if prs.iter().find(|p| p.number == number).is_some_and(|p| commonty_git_core::stack::stacked(&prs, p)) {
        return Err("the pull request below this one in its stack must merge first".into());
    }
    let (l, _) = local.fill(c, repo)?;
    let git = Git::at(&local.bare(repo));
    let base_ref = format!("refs/heads/{}", text(&t.base));
    let base_tip = l.target(&base_ref).ok_or("its base branch is gone")?;
    let head_tip = match head.fork {
        // a fork's branch, fetched from the site; only its author revises it
        Some(_) => fork_tip(local, &git, &head, number)?,
        None => l.target(&format!("refs/heads/{}", text(&head.branch))).ok_or("its branch is gone")?,
    };
    if t.revisions.last().is_none_or(|r| hex(&r.head) != head_tip) {
        if head.fork.is_some() {
            return Err("the fork's branch moved since its last revision: its author's app records the new one".into());
        }
        revise(c, local, h, repo, number)?;
        return Err("its branch moved since: a new revision is recorded, review it and merge again".into());
    }
    let title = match method {
        Method::Merge => format!("Merge pull request #{number} from {}\n\n{}", text(&head.branch), text(&t.title)),
        _ => format!("{} (#{number})", text(&t.title)),
    };
    let (merged, conflict) = merge_commit(&git, &base_tip, &head_tip, method, &title, &local.username)?;
    let merged = match (merged, conflict) {
        (Some(m), false) => m,
        _ => return Err("this branch has conflicts with its base: merge the base into it and push".into()),
    };
    land(c, local, h, repo, number, &merged, method)?;
    // squashed or rebased, those that were on it still hold its old commits:
    // moved onto the new ones
    let mut out = json!({ "merged": merged });
    if method != Method::Merge {
        for (n, _) in commonty_git_core::stack::retarget(&prs, number) {
            out["restacked"][n.to_string()] = restack(c, local, repo, n).unwrap_or_else(|e| json!({ "error": e }));
        }
    }
    Ok(out)
}

// Moves a pull request's base to `merged`, judged with the pull request's
// facts, records the merge, and retargets those stacked on it, as GitHub
// does
pub(crate) fn land(c: &mut dyn Storage, local: &Local, h: &Held, repo: &str, number: u64, merged: &str, method: Method) -> Result<(), String> {
    let t = h.fold.threads.iter().find(|t| t.number == number).ok_or("no such pull request")?;
    let prs = stack_prs(c, local, h, repo);
    let kept = local.kept(repo);
    let (l, _) = local.fill(c, repo)?;
    let git = Git::at(&local.bare(repo));
    let base_ref = format!("refs/heads/{}", text(&t.base));
    let listed: BTreeMap<String, String> = l.listing().into_iter().collect();
    let fresh = Fresh::sync(c, crate::device::Settings::seen(&local.dir, repo)?);
    let updates = [repo::Update { src: Some(merged.to_string()), dst: base_ref, force: false }];
    let (answers, _): (repo::Answers, Loaded) = repo::push_with(c, &git, repo, &local.username, &updates, &listed, &fresh, &kept, &|_, _| false, Some((number, method, &h.served, local.names_key.as_ref())));
    for (_, a) in answers {
        a?;
    }
    let rev = t.revisions.len() as u64;
    let mut records = vec![Body::Merged { thread: number, rev, method, commit: oid_bytes(merged) }];
    // those stacked on it move to its base, as GitHub retargets them
    for (n, base) in commonty_git_core::stack::retarget(&prs, number) {
        records.push(set(h, n, Field::Base, vec![], base, &c.owner())?);
    }
    write(c, h, repo, &records)
}

// usernames for keys, as far as the repositories' owners and the names this
// app knows say (the member's own)
pub fn names(c: &dyn Storage, local: &Local, h: Option<&Held>) -> BTreeMap<Key, String> {
    let mut m = BTreeMap::new();
    if let (Some(n), Some(h)) = (&local.names, h) {
        let mut keys: Vec<Key> = h.fold.threads.iter().flat_map(|t| std::iter::once(t.author).chain(t.comments.iter().map(|c| c.author)).chain(t.reviews.iter().map(|r| r.author))).collect();
        keys.sort();
        keys.dedup();
        for k in keys {
            if let Some(u) = n.name_of(&k) {
                m.insert(k, u);
            }
        }
    }
    m.insert(c.owner(), local.username.clone());
    m
}

pub fn ref_of(id: &str) -> Result<Ref, String> {
    let bytes = oid_bytes(id);
    collab::ref_key(&bytes).ok_or_else(|| "not a record".to_string())
}

pub fn verdict(s: &str) -> Result<Verdict, String> {
    match s {
        "approve" => Ok(Verdict::Approve),
        "changes" => Ok(Verdict::Changes),
        "comment" => Ok(Verdict::Comment),
        _ => Err("a review approves, asks for changes or comments".into()),
    }
}

pub fn method(s: &str) -> Result<Method, String> {
    match s {
        "merge" => Ok(Method::Merge),
        "squash" => Ok(Method::Squash),
        "rebase" => Ok(Method::Rebase),
        _ => Err("merge, squash or rebase".into()),
    }
}

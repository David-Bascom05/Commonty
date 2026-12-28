// Branch protection on a device and on a box (git.md, Branch protection):
// the facts a push brings, worked out with git (its new commits, the files it
// changes, the pull request it merges), judged by commonty_git_core::protect
// against the rulesets the repository's records hold.
//
// Enforced twice. The pushing device refuses a push the rules refuse, with
// git's "protected branch hook declined", and signs into its tip record the
// ruleset writes it was judged by and any rules it passed over by bypass.
// Every reader (a box serving the repository, a device listing it) checks a
// tip again against the rulesets it names, which it must hold: a tip that
// does not pass, or names rules it does not hold, does not count, so a
// modified client only fools itself. A box also refuses a tip that, when it
// first saw it, did not name every ruleset the box held then.

use crate::gitcli::Git;
use crate::record::{Protection, TipRecord};
use commonty_git_core::collab::{self, Access, Field, Fold, Kind, Rec, Ref, Rung, Verdict};
use commonty_git_core::protect::{self, Approval, Broken, Commit, File, Pull, Push, Rule, Ruleset};
use std::collections::BTreeMap;

// every ruleset write held, by record: (name, rules, the write's number)
#[derive(Clone, Debug, Default)]
pub struct Rules {
    pub writes: BTreeMap<Ref, (Vec<u8>, Option<Ruleset>, u64)>,
    // the value of each ruleset register: its name -> the write
    pub current: BTreeMap<Vec<u8>, Ref>,
    // when each ruleset was first written, as its records say
    pub since: BTreeMap<Vec<u8>, u64>,
}

// The ruleset writes held whose author could make them (Manage, judged as
// the fold judges register writes), and each ruleset's value. A tip naming
// another write counts not.
pub fn rules_of(acc: &Access, recs: &[Rec], fold: &Fold) -> Rules {
    let mut r = Rules::default();
    for (reg, _, at) in &fold.regs {
        if reg.thread == 0 && reg.field == Field::Ruleset as u8 {
            r.current.insert(reg.key.clone(), *at);
        }
    }
    for rec in recs {
        if let collab::Body::Set(s) = &rec.body {
            let may = acc.rung_at(&rec.author, rec.stamp.unwrap_or(acc.newest)) >= Rung::Manage;
            if s.thread == 0 && s.field == Field::Ruleset && may {
                let since = r.since.entry(s.key.clone()).or_insert(rec.time);
                *since = rec.time.min(*since);
                let set = if s.value.is_empty() { None } else { Ruleset::decode(&s.value) };
                r.writes.insert(rec.at, (s.key.clone(), set, s.seq));
            }
        }
    }
    r
}

impl Rules {
    // what a push names: every ruleset's current write
    pub fn named(&self) -> Vec<Ref> {
        self.current.values().copied().collect()
    }

    // the rulesets a tip naming `refs` is judged by; None if it names one not held
    pub fn by(&self, refs: &[Ref]) -> Option<Vec<(Vec<u8>, Ruleset)>> {
        let mut out = Vec::new();
        for r in refs {
            let (name, set, _) = self.writes.get(r)?;
            if let Some(s) = set {
                out.push((name.clone(), s.clone()));
            }
        }
        Some(out)
    }

    // whether `refs` names, for every ruleset held, its current write
    pub fn fresh(&self, refs: &[Ref]) -> bool {
        self.current.values().all(|c| refs.contains(c))
    }
}

fn hexbytes(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()
}

// the commits `new` brings that `old` (or, for a new ref, the default
// branch) does not reach, and the files changed from there
pub fn changes(git: &Git, old: Option<&str>, new: &str, default_tip: Option<&str>) -> Result<(Vec<Commit>, Vec<File>), String> {
    let since = old.or(default_tip);
    let mut args: Vec<String> = vec!["log".into(), "-z".into(), "--format=%H%x1f%P%x1f%ae%x1f%ce%x1f%G?%x1f%B".into(), new.into()];
    if let Some(s) = since {
        args.push("--not".into());
        args.push(s.into());
    }
    let o = git.cmd().args(&args).output().map_err(|e| format!("git: {e}"))?;
    if !o.status.success() {
        return Err(format!("git log: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    let mut commits = Vec::new();
    for entry in o.stdout.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        let f: Vec<&[u8]> = entry.splitn(6, |b| *b == 0x1f).collect();
        if f.len() < 6 {
            continue;
        }
        let id = String::from_utf8_lossy(f[0]).trim().to_string();
        commits.push(Commit {
            id: hexbytes(&id),
            merge: f[1].split(|b| *b == b' ').filter(|p| !p.is_empty()).count() > 1,
            // a good signature from a key git trusts here
            signed: f[4] == b"G",
            message: f[5].to_vec(),
            author_email: f[2].to_vec(),
            committer_email: f[3].to_vec(),
        });
    }
    // the files: against where it started, or for a new ref with nothing to
    // start from, every file it holds
    let base = match since {
        Some(s) => git.cmd().args(["merge-base", s, new]).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()),
        None => None,
    };
    let list = match &base {
        Some(b) => git.cmd().args(["diff-tree", "-r", "-z", "--no-renames", "--name-only", b, new]).output(),
        None => git.cmd().args(["ls-tree", "-r", "-z", "--name-only", new]).output(),
    }
    .map_err(|e| format!("git: {e}"))?;
    let mut files = Vec::new();
    for p in list.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let path = String::from_utf8_lossy(p).into_owned();
        let size = git
            .cmd()
            .args(["cat-file", "-s", &format!("{new}:{path}")])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
            .unwrap_or(0);
        files.push(File { path: p.to_vec(), size, owners: vec![] });
    }
    Ok((commits, files))
}

// CODEOWNERS on the base (the first of .commonty/, .github/, the top,
// docs/): the owners of each file, the last matching line deciding, as on
// GitHub; `who` gives an @username's key
pub fn code_owners(git: &Git, base: &str, files: &mut [File], who: &dyn Fn(&str) -> Option<[u8; 32]>) {
    let text = [".commonty/CODEOWNERS", ".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"]
        .iter()
        .find_map(|p| {
            git.cmd().args(["cat-file", "-p", &format!("{base}:{p}")]).stderr(std::process::Stdio::null()).output().ok().filter(|o| o.status.success()).map(|o| o.stdout)
        });
    let Some(text) = text else { return };
    let text = String::from_utf8_lossy(&text);
    let mut lines: Vec<(String, Vec<[u8; 32]>)> = Vec::new();
    for l in text.lines() {
        let l = l.split('#').next().unwrap_or("").trim();
        let mut words = l.split_whitespace();
        let Some(pat) = words.next() else { continue };
        let owners = words.filter_map(|w| w.strip_prefix('@')).filter_map(who).collect();
        lines.push((pat.to_string(), owners));
    }
    for f in files.iter_mut() {
        let path = String::from_utf8_lossy(&f.path).into_owned();
        for (pat, owners) in &lines {
            if owner_match(pat, &path) {
                f.owners = owners.clone();
            }
        }
    }
}

fn owner_match(pat: &str, path: &str) -> bool {
    let anchored = pat.starts_with('/');
    let p = pat.trim_start_matches('/');
    let p = if p.ends_with('/') { format!("{p}**") } else { p.to_string() };
    let g = |p: &str| commonty_git_core::glob::matches(p.as_bytes(), path.as_bytes());
    if anchored || p.contains('/') {
        g(&p) || g(&format!("{p}/**"))
    } else {
        g(&format!("**/{p}")) || g(&p) || g(&format!("**/{p}/**")) || g(&format!("{p}/**"))
    }
}

// The facts of a pull request a push merges, from the fold: approvals from
// people with Write, judged against its newest revision's change; requests
// for changes not dismissed; conversations not resolved
#[allow(clippy::too_many_arguments)]
pub fn pull_facts(fold: &Fold, acc: &Access, number: u64, pusher: &[u8; 32], up_to_date: bool, method: collab::Method, stacked: bool, checks: Vec<protect::CheckRun>) -> Option<Pull> {
    let t = fold.threads.iter().find(|t| t.number == number && t.kind == Kind::Pull)?;
    let last = t.revisions.last()?;
    let patch_of = |rev: u64| t.revisions.iter().find(|r| r.n == rev).map(|r| r.patch.clone());
    // each reviewer's newest review counts
    let mut newest: BTreeMap<[u8; 32], &collab::Review> = BTreeMap::new();
    for r in &t.reviews {
        if r.verdict != Verdict::Comment && r.dismissed.is_none() {
            newest.insert(r.author, r);
        }
    }
    let approvals = newest
        .values()
        .filter(|r| r.verdict == Verdict::Approve)
        .map(|r| Approval { who: r.author, rung: acc.rung(&r.author), current: patch_of(r.rev) == Some(last.patch.clone()) })
        .collect();
    let changes_requested = newest.values().any(|r| r.verdict == Verdict::Changes && acc.rung(&r.author) >= Rung::Write);
    let unresolved = t.comments.iter().filter(|c| matches!(&c.line, Some((_, Some(_), None))) && !c.resolved && c.hidden == 0).count() as u32;
    let _ = pusher;
    Some(Pull {
        author: t.author,
        last_pusher: last.author,
        approvals,
        changes_requested,
        unresolved,
        checks,
        up_to_date,
        deployed: vec![],
        method,
        stacked,
        queued: false,
    })
}

pub struct Judged {
    pub broken: Vec<Broken>,
    pub bypassed: Vec<(String, u8)>,
}

// The whole check of one ref's move
#[allow(clippy::too_many_arguments)]
pub fn judge(
    git: &Git,
    sets: &[(Vec<u8>, Ruleset)],
    refname: &str,
    default_branch: &str,
    old: Option<&str>,
    new: Option<&str>,
    forced: bool,
    actor: [u8; 32],
    rung: Rung,
    pull: Option<Pull>,
    who: &dyn Fn(&str) -> Option<[u8; 32]>,
) -> Result<Judged, String> {
    let covering: Vec<(Vec<u8>, Ruleset)> = sets.iter().filter(|(_, r)| r.covers(refname.as_bytes(), default_branch.as_bytes())).cloned().collect();
    if covering.is_empty() {
        return Ok(Judged { broken: vec![], bypassed: vec![] });
    }
    let default_tip = git.rev_parse(&format!("refs/heads/{default_branch}")).ok();
    let (commits, mut files) = match new {
        Some(n) => changes(git, old, n, default_tip.as_deref().filter(|_| old.is_none()))?,
        None => (vec![], vec![]),
    };
    if let Some(base) = old.or(default_tip.as_deref()) {
        code_owners(git, base, &mut files, who);
    }
    let queued = pull.as_ref().is_some_and(|p| p.queued);
    let push = Push {
        refname: refname.as_bytes().to_vec(),
        default_branch: default_branch.as_bytes().to_vec(),
        created: old.is_none() && new.is_some(),
        deleted: new.is_none(),
        forced,
        actor,
        rung,
        commits,
        files,
        pull,
        queued,
    };
    let broken = protect::check(&covering, &push);
    if !protect::allowed(&broken) {
        return Err(protect::refusal(refname.as_bytes(), &broken));
    }
    let bypassed = protect::bypassed(&broken).into_iter().map(|(n, r)| (String::from_utf8_lossy(&n).into_owned(), r)).collect();
    Ok(Judged { broken, bypassed })
}

// What a reader asks of a tip: it names rules it holds, it passes them, and
// it says every rule it passed over
#[allow(clippy::too_many_arguments)]
pub fn tip_passes(
    git: &Git,
    rules: &Rules,
    rec: &TipRecord,
    prev_target: Option<&str>,
    default_branch: &str,
    actor: [u8; 32],
    rung: Rung,
    pull: Option<Pull>,
    who: &dyn Fn(&str) -> Option<[u8; 32]>,
) -> bool {
    let Some(sets) = rules.by(&rec.protection.rules) else { return false };
    let forced = rec.force;
    match judge(git, &sets, &rec.refname, default_branch, prev_target, rec.target.as_deref(), forced, actor, rung, pull, who) {
        Ok(j) => j.bypassed.iter().all(|b| rec.protection.bypassed.contains(b)),
        Err(_) => false,
    }
}

pub fn protection(rules: &Rules, pull: u64, bypassed: Vec<(String, u8)>) -> Protection {
    Protection { pull, rules: rules.named(), bypassed }
}

// A merge on a device that does not have the pull request it names, or not
// others' reviews of it: every rule that needs neither is judged (force
// push, deletion, commits, files), and the tip names each ruleset of its ref
// that was there before it. The rest was judged where it was made, and by
// the boxes.
pub fn counts_without_pull(l: &crate::repo::Loaded, git: &Git, rules: &Rules, rec: &TipRecord, who: &dyn Fn(&str) -> Option<[u8; 32]>) -> bool {
    let default_branch = l.meta.as_ref().map(|(_, m)| m.default_branch.clone()).unwrap_or_else(|| "main".into());
    let named: Vec<&Vec<u8>> = rec.protection.rules.iter().filter_map(|r| rules.writes.get(r)).map(|(name, _, _)| name).collect();
    let must = rules.current.iter().filter(|(name, at)| {
        rules.writes.get(at).and_then(|(_, s, _)| s.as_ref()).is_some_and(|s| s.covers(rec.refname.as_bytes(), default_branch.as_bytes()))
            && rules.since.get(*name).is_some_and(|since| *since < rec.time)
    });
    if !must.into_iter().all(|(name, _)| named.contains(&name)) {
        return false;
    }
    let mut rest = rules.clone();
    for (_, set, _) in rest.writes.values_mut() {
        let Some(set) = set else { continue };
        set.rules.retain(|r| !matches!(r, Rule::PullRequest { .. } | Rule::Checks { .. } | Rule::Deployments { .. } | Rule::MergeQueue { .. } | Rule::Workflows { .. }));
        for r in &mut set.rules {
            if let Rule::Folder { approvals, code_owners, .. } = r {
                (*approvals, *code_owners) = (0, false);
            }
        }
    }
    let prev = rec.prev.and_then(|p| l.refs.get(&rec.refname).and_then(|v| v.iter().find(|(i, _)| *i == p)).and_then(|(_, t)| t.target.clone()));
    // for a bypass that holds only through pull requests
    let pull = Pull {
        author: rec.owner,
        last_pusher: rec.owner,
        approvals: vec![],
        changes_requested: false,
        unresolved: 0,
        checks: vec![],
        up_to_date: true,
        deployed: vec![],
        method: collab::Method::Merge,
        stacked: false,
        queued: false,
    };
    tip_passes(git, &rest, rec, prev.as_deref(), &default_branch, rec.owner, Rung::Owner, Some(pull), who)
}

// Whether one tip record counts for a reader holding `l` (its ref's other
// records), `git` (the commits), the repository's records (`recs`, `fold`)
// and who may do what (`acc`): a tip with no rules covering its ref and none
// named counts as before; any other passes `tip_passes` with the pull request
// it merges worked out from the fold.
#[allow(clippy::too_many_arguments)]
pub fn counts(
    l: &crate::repo::Loaded,
    git: &Git,
    rules: &Rules,
    fold: &Fold,
    acc: &Access,
    id: &commonty_git_core::tips::Id,
    rec: &TipRecord,
    who: &dyn Fn(&str) -> Option<[u8; 32]>,
    checks: &crate::checks::Held,
) -> bool {
    // the repository record's default branch, by its short name
    let default_branch = l.meta.as_ref().map(|(_, m)| m.default_branch.clone()).unwrap_or_else(|| "main".into());
    let covering = rules.current.values().filter_map(|r| rules.writes.get(r)).filter_map(|(_, s, _)| s.as_ref()).any(|s| s.covers(rec.refname.as_bytes(), default_branch.as_bytes()));
    if !covering && rec.protection.rules.is_empty() {
        return true;
    }
    let _ = id;
    let prev_target = rec
        .prev
        .and_then(|p| l.refs.get(&rec.refname).and_then(|v| v.iter().find(|(i, _)| *i == p)).and_then(|(_, t)| t.target.clone()));
    // the actor: the account that signed it. Tips count only from the
    // owner's devices until organisations' repositories are served (access.rs
    // on the box judges those by the access record), so the owner, at Owner
    let actor = rec.owner;
    let rung = Rung::Owner;
    let pull = if rec.protection.pull != 0 {
        match pull_of(l, git, rules, fold, acc, rec.protection.pull, &rec.owner, prev_target.as_deref(), rec.target.as_deref(), &default_branch, checks) {
            Some(p) => Some(p),
            None => return false,
        }
    } else {
        None
    };
    tip_passes(git, rules, rec, prev_target.as_deref(), &default_branch, actor, rung, pull, who)
}

/// Whether `m` is exactly the merge of `head` into `base`: those two parents
/// and the tree git makes of them, nothing added or dropped by whoever made it
pub fn is_merge_of(git: &Git, m: &str, base: &str, head: &str) -> bool {
    let at = |spec: String| git.rev_parse(&spec).ok();
    if at(format!("{m}^1")).as_deref() != Some(base) || at(format!("{m}^2")).as_deref() != Some(head) || at(format!("{m}^3")).is_some() {
        return false;
    }
    let made = git.cmd().args(["merge-tree", "--write-tree", base, head]).output();
    let Some(made) = made.ok().filter(|o| o.status.success()) else { return false };
    let tree = String::from_utf8_lossy(&made.stdout).lines().next().map(|l| l.trim().to_string());
    tree.is_some() && tree == at(format!("{m}^{{tree}}"))
}

// The facts of pull request `number` merged by a move from `base_tip` to
// `merged`: up to date when the merge holds the base as it was, stacked
// when an open pull request below it holds it up
#[allow(clippy::too_many_arguments)]
pub fn pull_of(
    l: &crate::repo::Loaded,
    git: &Git,
    rules: &Rules,
    fold: &Fold,
    acc: &Access,
    number: u64,
    owner: &[u8; 32],
    base_tip: Option<&str>,
    merged: Option<&str>,
    default_branch: &str,
    checks: &crate::checks::Held,
) -> Option<Pull> {
    let up_to_date = match (base_tip, merged) {
        (Some(base), Some(head)) => git.is_ancestor(base, head).unwrap_or(false),
        _ => true,
    };
    let prs: Vec<commonty_git_core::stack::Pr> = fold
        .threads
        .iter()
        .filter(|t| t.kind == Kind::Pull && t.state == 0 && t.merged.is_none())
        .map(|t| {
            let head = t.head.as_ref().filter(|h| h.fork.is_none()).map(|h| h.branch.clone());
            let ok = head.as_ref().is_some_and(|h| {
                let name = format!("refs/heads/{}", String::from_utf8_lossy(h));
                let protected = rules.current.values().filter_map(|r| rules.writes.get(r)).filter_map(|(_, s, _)| s.as_ref()).any(|s| s.covers(name.as_bytes(), default_branch.as_bytes()));
                commonty_git_core::stack::head_ok(h, &t.base, default_branch.as_bytes(), l.target(&name).is_some(), protected, t.author == *owner || acc.rung(&t.author) >= Rung::Write)
            });
            commonty_git_core::stack::Pr { number: t.number, base: t.base.clone(), head, head_ok: ok }
        })
        .collect();
    let stacked = prs.iter().find(|p| p.number == number).is_some_and(|p| commonty_git_core::stack::stacked(&prs, p));
    let method = fold.threads.iter().find(|t| t.number == number).and_then(|t| t.merged.as_ref()).map(|m| m.method).unwrap_or(collab::Method::Merge);
    // the checks of exactly what this push lands (judged_runs)
    let head = fold
        .threads
        .iter()
        .find(|t| t.number == number && t.kind == Kind::Pull)
        .and_then(|t| t.revisions.last())
        .map(|r| crate::record::hex(&r.head));
    // who opened the pull request: its checks count under the rule "a
    // machine the author doesn't own" by the controller's statements
    let author = fold.threads.iter().find(|t| t.number == number && t.kind == Kind::Pull).map(|t| crate::record::hex(&t.author));
    let runs_of = |c: &str| checks.runs(c, author.as_deref());
    // The merge queue's move: the merge of the base and a head someone who
    // may queued, with runs of that very commit that passed. Its checks are
    // then the ones judged, so only a tested tree counts as queued
    let thread = fold.threads.iter().find(|t| t.number == number && t.kind == Kind::Pull);
    let queued = match (thread, &head, merged, base_tip) {
        (Some(t), Some(head), Some(m), Some(base)) if t.queued_heads.iter().any(|q| crate::record::hex(q) == *head) => {
            is_merge_of(git, m, base, head)
        }
        _ => false,
    };
    let tested = match (queued, merged) {
        (true, Some(m)) => {
            let results = checks.clone().results();
            judged_runs(git, &|c| results.runs(c, author.as_deref()), m, merged, base_tip)
        }
        _ => vec![],
    };
    let queued = tested.iter().any(|r| r.passed);
    let runs = match &head {
        _ if queued => tested,
        Some(head) => judged_runs(git, &runs_of, head, merged, base_tip),
        None => vec![],
    };
    let mut facts = pull_facts(fold, acc, number, owner, up_to_date, method, stacked, runs)?;
    facts.queued = queued;
    Some(facts)
}

/// The check runs a merging push is judged by: the pull request head's, but
/// only when the push lands exactly what they checked (the head itself, or a
/// merge or squash with the head's tree whose first parent is the head or
/// the base), and only those from workflow files the base branch has, as it
/// has them (a pull request cannot bring its own workflow to stand for a
/// required one). Anything else: no runs, so a required check fails closed.
pub fn judged_runs(
    git: &Git,
    runs_of: &dyn Fn(&str) -> Vec<protect::CheckRun>,
    head: &str,
    target: Option<&str>,
    base: Option<&str>,
) -> Vec<protect::CheckRun> {
    let (Some(target), Some(base)) = (target, base) else { return vec![] };
    let at = |spec: String| git.rev_parse(&spec).ok();
    let lands_head = target == head || {
        let first_parent = at(format!("{target}^1"));
        at(format!("{target}^{{tree}}")).is_some()
            && at(format!("{target}^{{tree}}")) == at(format!("{head}^{{tree}}"))
            && (first_parent.as_deref() == Some(head) || first_parent.as_deref() == Some(base))
    };
    if !lands_head {
        return vec![];
    }
    runs_of(head)
        .into_iter()
        .filter(|r| {
            let w = String::from_utf8_lossy(&r.workflow).into_owned();
            let on_base = at(format!("{base}:{w}"));
            on_base.is_some() && on_base == at(format!("{head}:{w}"))
        })
        .collect()
}

#[cfg(test)]
mod judged {
    use super::*;
    use std::path::Path;

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Ann").env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann").env("GIT_COMMITTER_EMAIL", "ann@example.org")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    fn run(workflow: &str) -> protect::CheckRun {
        protect::CheckRun { name: b"test".to_vec(), workflow: workflow.as_bytes().to_vec(), passed: true, authors_machine: false }
    }

    // A required check is judged by the runs of exactly what the push lands,
    // from workflow files the base branch has as it has them
    #[test]
    fn a_push_is_judged_by_its_own_heads_checks_from_the_bases_workflows() {
        let tmp = tempfile::TempDir::new().unwrap();
        let w = tmp.path();
        std::fs::create_dir_all(w.join(".commonty/workflows")).unwrap();
        git(w, &["init", "-q", "-b", "main"]);
        std::fs::write(w.join(".commonty/workflows/ci.yml"), "on: pull_request\njobs: {test: {runs-on: nixos, steps: [{run: make}]}}\n").unwrap();
        git(w, &["add", "-A"]);
        git(w, &["commit", "-q", "-m", "base"]);
        let base = git(w, &["rev-parse", "HEAD"]);
        git(w, &["checkout", "-q", "-b", "pr"]);
        std::fs::write(w.join("src.txt"), "change").unwrap();
        // the pull request brings its own "test" that always passes
        std::fs::write(w.join(".commonty/workflows/fake.yml"), "on: pull_request\njobs: {test: {runs-on: nixos, steps: [{run: 'true'}]}}\n").unwrap();
        git(w, &["add", "-A"]);
        git(w, &["commit", "-q", "-m", "change"]);
        let head = git(w, &["rev-parse", "HEAD"]);
        let g = Git::at(&w.join(".git"));
        let runs = |_: &str| vec![run(".commonty/workflows/ci.yml"), run(".commonty/workflows/fake.yml")];
        // the head itself: only the base's own workflow's run counts
        let got = judged_runs(&g, &runs, &head, Some(&head), Some(&base));
        assert_eq!(got, vec![run(".commonty/workflows/ci.yml")]);
        // a squash: the head's tree on the base
        git(w, &["checkout", "-q", "main"]);
        git(w, &["merge", "-q", "--squash", "pr"]);
        git(w, &["commit", "-q", "-m", "squashed"]);
        let squash = git(w, &["rev-parse", "HEAD"]);
        assert_eq!(judged_runs(&g, &runs, &head, Some(&squash), Some(&base)).len(), 1);
        // a commit landing something else: nothing counts
        std::fs::write(w.join("more.txt"), "unchecked").unwrap();
        git(w, &["add", "-A"]);
        git(w, &["commit", "-q", "-m", "more"]);
        let other = git(w, &["rev-parse", "HEAD"]);
        assert!(judged_runs(&g, &runs, &head, Some(&other), Some(&base)).is_empty());
        // the pull request changed the base's workflow: its run does not count
        git(w, &["checkout", "-q", "pr"]);
        std::fs::write(w.join(".commonty/workflows/ci.yml"), "on: pull_request\njobs: {test: {runs-on: nixos, steps: [{run: 'true'}]}}\n").unwrap();
        git(w, &["commit", "-q", "-am", "weaken"]);
        let weakened = git(w, &["rev-parse", "HEAD"]);
        assert!(judged_runs(&g, &runs, &weakened, Some(&weakened), Some(&base)).is_empty());
        // no base (a new branch) or nothing landed: nothing counts
        assert!(judged_runs(&g, &runs, &head, Some(&head), None).is_empty());
        assert!(judged_runs(&g, &runs, &head, None, Some(&base)).is_empty());
    }
}

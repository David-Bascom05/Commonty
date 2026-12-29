// Pull requests raise their workflows (docs/design/ci.md, Triggers; Who may
// trigger): on the repository owner's device, each open pull request's
// newest revision, from the collaboration records, is dispatched once as a
// `pull_request` event (`opened`, then `synchronize`), the job run on its
// head commit. Whoever has no Write on the repository, or opened it from a
// fork, waits: the jobs are queued as `wait` with no secret, and are
// dispatched again, to run, once someone with Write approved that revision.
// A fork's head is fetched from the site and bundled by the box from the
// fork itself.

use crate::app::Local;
use crate::dispatch::{dispatch, workflow_files, Dispatch, JobSpec, PullSource, Queue};
use crate::gitcli::Git;
use crate::record::Key;
use crate::storage::Storage;
use commonty_ci_core::trigger::SecretMode;
use commonty_ci_workflow::event::{Event, Repo};
use commonty_git_core::collab::{Access, Body, Fold, Kind, Rec, Rung, Verdict};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// An open pull request's newest revision, as the records fold it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub rev: u64,
    pub title: String,
    pub draft: bool,
    pub base: String,
    pub base_sha: String,
    pub head: String,
    pub head_sha: String,
    /// the fork's owner (storage key) and repository; none for a branch here
    pub fork: Option<(Key, String)>,
    pub author: Key,
    /// the author has Write on the repository
    pub writer: bool,
    /// someone with Write approved this revision's exact content, and it stands
    pub approved: bool,
    /// the revision's content (head, base, patch)
    pub content: String,
}

fn commit(b: &[u8]) -> Option<String> {
    (b.len() == 20).then(|| crate::record::hex(b))
}

/// A revision's content: head, base and patch
pub fn content(head: &[u8], base: &[u8], patch: &[u8]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    for part in [head, base, patch] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part);
    }
    crate::record::hex(&h.finalize())
}

/// Every content posted for each (pull request, revision number), as the
/// records hold them: more than one means the revision was replaced
fn contents(recs: &[Rec]) -> BTreeMap<(u64, u64), std::collections::BTreeSet<String>> {
    let mut out: BTreeMap<(u64, u64), std::collections::BTreeSet<String>> = BTreeMap::new();
    for r in recs {
        if let Body::Revision { thread, n, head, base, patch } = &r.body {
            out.entry((*thread, *n)).or_default().insert(content(head, base, patch));
        }
    }
    out
}

/// Every open pull request's newest revision. `seen`: the content each
/// revision had when this device first dispatched it; an approval holds only
/// for the content it was given on (commonty_ci_core::trigger::approval_holds)
pub fn open_pulls(acc: &Access, fold: &Fold, recs: &[Rec], seen: &Seen) -> Vec<Pull> {
    let posted = contents(recs);
    let mut out = Vec::new();
    for t in &fold.threads {
        if t.kind != Kind::Pull || t.state != 0 || t.merged.is_some() || t.hidden != 0 {
            continue;
        }
        let (Some(head), Some(rev)) = (&t.head, t.revisions.iter().max_by_key(|r| r.n)) else { continue };
        let (Some(head_sha), Some(base_sha)) = (commit(&rev.head), commit(&rev.base)) else { continue };
        let writer = acc.rung(&t.author) >= Rung::Write && head.fork.is_none();
        let now = content(&rev.head, &rev.base, &rev.patch);
        // a review of this revision, given after it was posted
        let review = t.reviews.iter().any(|r| {
            r.rev == rev.n && r.verdict == Verdict::Approve && r.dismissed.is_none() && acc.rung(&r.author) >= Rung::Write && r.time >= rev.time
        });
        let same = seen.pulls.get(&t.number).is_none_or(|s| s.rev != rev.n || s.content == now);
        let once = posted.get(&(t.number, rev.n)).is_some_and(|c| c.len() == 1);
        let approved = commonty_ci_core::trigger::approval_holds(review, same, once);
        out.push(Pull {
            number: t.number,
            rev: rev.n,
            title: String::from_utf8_lossy(&t.title).into_owned(),
            draft: t.draft,
            base: String::from_utf8_lossy(&t.base).into_owned(),
            base_sha,
            head: String::from_utf8_lossy(&head.branch).into_owned(),
            head_sha,
            fork: head.fork.as_ref().map(|(k, r)| (*k, String::from_utf8_lossy(r).into_owned())),
            author: t.author,
            writer,
            approved,
            content: now,
        });
    }
    out
}

/// What was dispatched of a pull request: its revision, that revision's
/// content, and whether its jobs were let run (false: they wait for an
/// approval)
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Dispatched {
    pub rev: u64,
    pub content: String,
    pub ran: bool,
    /// asked for once more (queue.rs, again): true for every job
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<bool>,
    /// and then only this workflow's
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<String>,
    /// and of it only this leg, with what it takes
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Seen {
    pub pulls: BTreeMap<u64, Dispatched>,
}

impl Seen {
    fn path(local: &Local, repo: &str) -> std::path::PathBuf {
        local.dir.join("ci").join("pulls").join(format!("{repo}.json"))
    }
    pub fn load(local: &Local, repo: &str) -> Seen {
        std::fs::read(Self::path(local, repo)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self, local: &Local, repo: &str) -> Result<(), String> {
        let p = Self::path(local, repo);
        std::fs::create_dir_all(p.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
        let tmp = p.with_extension("part");
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
    }
    /// The pull requests to dispatch now, each with its action: a revision
    /// not dispatched yet, one whose content changed (a new revision, not
    /// approved), or one that waited and was approved since
    pub fn due(&self, pulls: &[Pull]) -> Vec<(Pull, &'static str)> {
        let action = |p: &Pull| if p.rev == 1 { "opened" } else { "synchronize" };
        pulls
            .iter()
            .filter(|p| match self.pulls.get(&p.number) {
                None => true,
                Some(d) if d.rev < p.rev || d.content != p.content || d.again.is_some() => true,
                Some(d) => d.rev == p.rev && !d.ran && p.approved,
            })
            .map(|p| (p.clone(), action(p)))
            .collect()
    }
}

/// The pull requests whose dispatched revision has `commit` as its head are
/// due once more; their numbers. A closed one is never due, so its mark does
/// nothing
pub fn again(c: &mut dyn Storage, local: &Local, repo: &str, commit: &str, all: bool, only: Option<crate::queue::Only>) -> Result<Vec<u64>, String> {
    let Some(h) = crate::collabapp::held(c, local, &local.username, repo, false)? else { return Ok(vec![]) };
    let mut seen = Seen::load(local, repo);
    let mut due = Vec::new();
    for t in h.fold.threads.iter().filter(|t| t.kind == Kind::Pull && t.state == 0 && t.merged.is_none() && t.hidden == 0) {
        let head = t.revisions.iter().max_by_key(|r| r.n).map(|r| crate::record::hex(&r.head));
        if head.as_deref() == Some(commit) {
            if let Some(d) = seen.pulls.get_mut(&t.number) {
                // two workflows asked for before the pass over them: all of
                // them; two jobs of one: all of it
                let same = |o: &crate::queue::Only| d.again.is_none() || d.only.as_deref() == Some(o.workflow);
                let one = only.filter(same);
                d.job = one.and_then(|o| o.job).filter(|j| d.again.is_none() || d.job.as_deref() == Some(j)).map(String::from);
                d.only = one.map(|o| o.workflow.to_string());
                d.again = Some(all || d.again == Some(true));
                due.push(t.number);
            }
        }
    }
    seen.save(local, repo)?;
    Ok(due)
}

/// The repository's pull requests dispatched as they are due. `names`: a
/// storage key's username (the names log), for a fork's owner and the
/// author. Returns the jobs queued.
pub fn queue(
    c: &mut dyn Storage,
    local: &Local,
    repo: &str,
    names: &dyn Fn(&Key) -> Option<String>,
    allowance_left: bool,
    now: u64,
) -> Result<Vec<JobSpec>, String> {
    let (meta, public) = crate::repo::locate(c, repo);
    let Some((_, meta)) = meta else { return Err("no such repository".into()) };
    let Some(rid) = meta.rid else { return Ok(vec![]) };
    let owner = c.owner();
    let signers = c.signers();
    let served = match (&local.site, public) {
        (Some(site), true) => crate::talk::fetch(site, &local.username, repo).unwrap_or_default(),
        _ => vec![],
    };
    // without the names key every opening is left out (talk::load)
    let recs = crate::talk::load(crate::repo::area(c, repo, public).as_mut(), &owner, &rid, &signers, &served, local.names_key.as_ref());
    let acc = crate::talk::access(&owner, public);
    let fold = commonty_git_core::collab::fold(&acc, &recs);
    let mut seen = Seen::load(local, repo);
    let due = seen.due(&open_pulls(&acc, &fold, &recs, &seen));
    if due.is_empty() {
        return Ok(vec![]);
    }
    local.fill(c, repo)?;
    let bare = local.bare(repo);
    let r = Repo { owner: local.username.clone(), name: repo.into(), default_branch: meta.default_branch.clone(), public };
    let settings = commonty_ci_workflow::Settings { on_failure: crate::secrets::on_failure(c, repo), ..Default::default() };
    let queue = Queue::at(&local.dir);
    // only actions already pinned: a pull request never pins new ones
    let lock = crate::actions::lock(c, repo)?;
    let lock = crate::actions::signed_for_job(c, &lock);
    let mut queued = Vec::new();
    for (p, action) in due {
        let fork = match &p.fork {
            Some((k, fork_repo)) => {
                let user = names(k).ok_or("a fork whose owner has no name")?;
                Some((Repo { owner: user, name: fork_repo.clone(), default_branch: p.head.clone(), public: true }, *k))
            }
            None => None,
        };
        // the head commit: this repository's branch, or a fork's, fetched
        // from the site into a copy of its own; refused unless the fork's
        // branch is exactly the revision's head
        let at = match &fork {
            Some((f, _)) => match fetch_fork(local, repo, p.number, f, &p.head, &p.head_sha) {
                Ok(dir) => dir,
                Err(e) => {
                    eprintln!("git: {repo}: pull request #{}: {e}", p.number);
                    continue;
                }
            },
            None => bare.clone(),
        };
        if !Git::at(&at).has(&p.head_sha) {
            eprintln!("git: {repo}: pull request #{}: its head is not here yet", p.number);
            continue;
        }
        // one workflow asked for again; a new revision runs them all
        let (only, job) = seen.pulls.get(&p.number).filter(|d| d.again.is_some() && d.rev == p.rev && d.content == p.content).map(|d| (d.only.clone(), d.job.clone())).unwrap_or_default();
        let mut files = workflow_files(&at, &p.head_sha, &settings.folder)?;
        files.retain(|(path, _)| only.as_ref().is_none_or(|w| path == w));
        let author = names(&p.author).unwrap_or_else(|| crate::record::hex(&p.author)[..12].to_string());
        let event = Event::pull_request(&r, false, action, p.number, &p.title, &p.base, &p.base_sha, &p.head, &p.head_sha, fork.as_ref().map(|(f, _)| f), p.draft, &author, &author, None);
        let d = Dispatch {
            repo: &r,
            settings: &settings,
            account_mode: SecretMode::Broker,
            who: commonty_ci_workflow::Who { writer: p.writer, approved: p.approved },
            allowance_left,
            now,
            actions: Some(&lock),
            // a fork's jobs never hold a secret, and the box bundles the fork
            pull: Some(PullSource { number: p.number, fork: fork.as_ref().map(|(f, k)| (crate::record::hex(k), f.name.clone())) }),
            once: None,
            job: job.as_deref(),
        };
        // the jobs that waited for this revision go: dispatched again below
        for old in queue.list() {
            if old.repo == repo && old.runs == "wait" && old.commit == p.head_sha {
                queue.take(&old.job)?;
            }
        }
        let (specs, invalid) = dispatch(&d, &files, &event, &queue)?;
        if only.is_none() {
            queue.runs().looked(repo, &event.git_ref, &event.sha, &invalid);
        }
        for (path, why) in invalid {
            eprintln!("git: {repo}: {path}: {why}");
        }
        let ran = specs.iter().all(|s| s.runs != "wait");
        // asked for once more: what passed on the head is not run again
        if seen.pulls.get(&p.number).is_some_and(|d| d.again == Some(false)) {
            let held = crate::checks::Held::from_area(crate::repo::area(c, repo, public).as_mut(), &signers, format!("{}/{repo}", local.username)).results();
            crate::queue::prove(&held.runs(&p.head_sha, None), &specs, &queue)?;
        }
        queued.extend(specs);
        seen.pulls.insert(p.number, Dispatched { rev: p.rev, content: p.content.clone(), ran, again: None, only: None, job: None });
    }
    seen.save(local, repo)?;
    Ok(queued)
}

/// A fork's copy of a pull request's head, for this device to read its
/// workflows and for the sender to check before the job leaves
pub fn fork_copy(local: &Local, repo: &str, number: u64) -> std::path::PathBuf {
    local.dir.join("ci").join("pulls").join(format!("{repo}-{number}.git"))
}

/// The fork's branch fetched from the site into the pull request's own copy:
/// refused when the fetch fails or the branch is not the revision's head
fn fetch_fork(local: &Local, repo: &str, number: u64, fork: &Repo, branch: &str, head_sha: &str) -> Result<std::path::PathBuf, String> {
    let site = local.site.as_ref().ok_or("no site to fetch the fork from")?;
    let dir = fork_copy(local, repo, number);
    if !dir.join("HEAD").exists() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let o = std::process::Command::new("git").args(["init", "-q", "--bare"]).arg(&dir).output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err("the fork's copy could not be made".into());
        }
    }
    let git = Git::at(&dir);
    let url = format!("{site}/{}/{}.git", fork.owner, fork.name);
    let o = git.cmd().args(["fetch", "-q", "--no-tags", &url, &format!("+refs/heads/{branch}:refs/heads/pull")]).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err("the fork's branch could not be fetched".into());
    }
    if pull_head(&dir).as_deref() != Some(head_sha) {
        return Err("the fork's branch is not the revision's head".into());
    }
    Ok(dir)
}

/// Whether `commit` is exactly the fork branch's head as last fetched for the
/// pull request: what a fork's job may be sent with
pub fn fork_head_is(local: &Local, repo: &str, number: u64, commit: &str) -> bool {
    pull_head(&fork_copy(local, repo, number)).as_deref() == Some(commit)
}

/// The fork branch's commit in a pull request's copy
pub fn pull_head(dir: &std::path::Path) -> Option<String> {
    let o = Git::at(dir).cmd().args(["rev-parse", "--verify", "-q", "refs/heads/pull^{commit}"]).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(number: u64, rev: u64, approved: bool) -> Pull {
        Pull {
            number, rev, title: "t".into(), draft: false, base: "main".into(), base_sha: "a".repeat(40),
            head: "x".into(), head_sha: "b".repeat(40), fork: Some(([7; 32], "fork".into())), author: [7; 32],
            writer: false, approved, content: "c1".into(),
        }
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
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

    // A stranger's pull request from a fork waits, with no secret, until
    // someone with Write approves that revision; then it runs on any box,
    // still with no secret, though its workflow names one
    #[test]
    fn a_strangers_pull_request_waits_and_never_gets_a_secret() {
        let tmp = tempfile::TempDir::new().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir_all(w.join(".commonty/workflows")).unwrap();
        git(&w, &["init", "-q", "-b", "main"]);
        std::fs::write(
            w.join(".commonty/workflows/ci.yml"),
            "on: pull_request\njobs:\n  test:\n    runs-on: nixos\n    steps: [{run: 'echo ${{ secrets.TOKEN }}'}]\n",
        )
        .unwrap();
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-q", "-m", "one"]);
        let head = git(&w, &["rev-parse", "HEAD"]);
        let bare = tmp.path().join("bare.git");
        git(tmp.path(), &["clone", "-q", "--bare", w.to_str().unwrap(), bare.to_str().unwrap()]);
        let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: true };
        let fork = Repo { owner: "bob".into(), name: "tool".into(), default_branch: "x".into(), public: true };
        let files = workflow_files(&bare, &head, ".commonty").unwrap();
        let event = Event::pull_request(&repo, false, "opened", 3, "t", "main", &head, "x", &head, Some(&fork), false, "bob", "bob", None);
        let settings = commonty_ci_workflow::Settings::default();
        let queue = Queue::at(tmp.path());
        let run = |approved: bool| {
            let d = Dispatch {
                repo: &repo, settings: &settings, account_mode: SecretMode::Unrestricted,
                who: commonty_ci_workflow::Who { writer: false, approved }, allowance_left: true, now: 1_000, actions: None, pull: None, once: None,
                job: None,
            };
            let (specs, _) = dispatch(&d, &files, &event, &queue).unwrap();
            for s in &specs {
                queue.take(&s.job).unwrap();
            }
            specs
        };
        let waiting = run(false);
        assert_eq!(waiting.len(), 1);
        assert_eq!((waiting[0].runs.as_str(), waiting[0].secrets.as_str()), ("wait", "none"));
        assert!(waiting[0].fork);
        let approved = run(true);
        assert_eq!((approved[0].runs.as_str(), approved[0].secrets.as_str()), ("any-box", "none"));
        assert!(approved[0].fork);
    }

    fn rec(author: u8, b: u8, time: u64, body: Body) -> Rec {
        Rec { at: commonty_git_core::collab::Ref { batch: [b; 16], index: 0 }, author: [author; 32], time, stamp: None, body }
    }
    fn revision(n: u64, head: u8) -> Body {
        Body::Revision { thread: 1, n, head: vec![head; 20], base: vec![2; 20], patch: vec![head; 20] }
    }

    // An approval holds for the content it was given on: the stranger's code
    // pushed again under the same revision number after it was approved
    // does not run, nor content other than what this device first saw
    #[test]
    fn a_force_push_after_approval_does_not_run() {
        use commonty_git_core::collab::{Head, Open};
        let acc = crate::talk::access(&[1; 32], true);
        let opened = Body::Open(Open {
            number: 1, kind: Kind::Pull, salt: [3; 16], ticket: [4; 64], title: b"change".to_vec(), body: vec![],
            head: Some(Head { base: b"main".to_vec(), branch: b"x".to_vec(), fork: Some(([9; 32], b"tool".to_vec())), draft: false }),
        });
        let approve = Body::Review { thread: 1, rev: 1, verdict: Verdict::Approve, text: vec![] };
        let mut recs = vec![rec(9, 1, 10, opened), rec(9, 2, 11, revision(1, 5)), rec(1, 3, 20, approve.clone())];
        let none = Seen::default();
        let pulls = open_pulls(&acc, &commonty_git_core::collab::fold(&acc, &recs), &recs, &none);
        assert!(pulls[0].approved && !pulls[0].writer);
        // an approval given before the revision was posted does not count
        let early = vec![recs[0].clone(), rec(9, 2, 30, revision(1, 5)), rec(1, 3, 20, approve)];
        assert!(!open_pulls(&acc, &commonty_git_core::collab::fold(&acc, &early), &early, &none)[0].approved);
        // what this device dispatched: the approved content, waiting
        let mut seen = Seen::default();
        seen.pulls.insert(1, Dispatched { rev: 1, content: pulls[0].content.clone(), ran: false, again: None, only: None, job: None });
        assert_eq!(seen.due(&pulls).len(), 1);
        // the stranger posts other code as revision 1 after the approval
        recs.push(rec(9, 4, 25, revision(1, 6)));
        let pulls = open_pulls(&acc, &commonty_git_core::collab::fold(&acc, &recs), &recs, &seen);
        assert!(!pulls[0].approved);
        let due = seen.due(&pulls);
        assert_eq!(due.len(), 1);
        assert!(!due[0].0.approved);
        // dispatched as waiting, it stays unapproved: two contents were posted
        seen.pulls.insert(1, Dispatched { rev: 1, content: pulls[0].content.clone(), ran: false, again: None, only: None, job: None });
        let pulls = open_pulls(&acc, &commonty_git_core::collab::fold(&acc, &recs), &recs, &seen);
        assert!(!pulls[0].approved && seen.due(&pulls).is_empty());
    }

    // a fork's job is sent only with exactly the commit the fork's branch
    // had when it was fetched for the pull request
    #[test]
    fn a_fork_commit_not_on_the_pull_requests_branch_is_refused() {
        let tmp = tempfile::TempDir::new().unwrap();
        let local = Local::new(tmp.path(), "ann");
        assert!(!fork_head_is(&local, "tool", 3, &"a".repeat(40)));
        let w = tmp.path().join("w");
        std::fs::create_dir_all(&w).unwrap();
        git(&w, &["init", "-q", "-b", "x"]);
        std::fs::write(w.join("f"), "1").unwrap();
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-q", "-m", "one"]);
        let one = git(&w, &["rev-parse", "HEAD"]);
        std::fs::write(w.join("f"), "2").unwrap();
        git(&w, &["commit", "-q", "-am", "two"]);
        let two = git(&w, &["rev-parse", "HEAD"]);
        let copy = fork_copy(&local, "tool", 3);
        std::fs::create_dir_all(&copy).unwrap();
        git(&copy, &["init", "-q", "--bare"]);
        git(&copy, &["fetch", "-q", w.to_str().unwrap(), "+refs/heads/x:refs/heads/pull"]);
        assert!(fork_head_is(&local, "tool", 3, &two));
        // an older commit of the branch, or another pull request's: no
        assert!(!fork_head_is(&local, "tool", 3, &one));
        assert!(!fork_head_is(&local, "tool", 4, &two));
    }

    // a revision is dispatched once; one that waited is dispatched again
    // once approved, and never again after it ran
    #[test]
    fn each_revision_once_and_a_waiting_one_again_when_approved() {
        let mut seen = Seen::default();
        let due = seen.due(&[pull(4, 1, false)]);
        assert_eq!(due.iter().map(|(p, a)| (p.number, *a)).collect::<Vec<_>>(), [(4, "opened")]);
        seen.pulls.insert(4, Dispatched { rev: 1, content: "c1".into(), ran: false, again: None, only: None, job: None });
        assert!(seen.due(&[pull(4, 1, false)]).is_empty());
        assert_eq!(seen.due(&[pull(4, 1, true)]).len(), 1);
        seen.pulls.insert(4, Dispatched { rev: 1, content: "c1".into(), ran: true, again: None, only: None, job: None });
        assert!(seen.due(&[pull(4, 1, true)]).is_empty());
        let due = seen.due(&[pull(4, 2, false)]);
        assert_eq!(due[0].1, "synchronize");
        // the same number with other content is a new revision
        let mut swapped = pull(4, 1, false);
        swapped.content = "c2".into();
        assert_eq!(seen.due(&[swapped]).len(), 1);
    }
}

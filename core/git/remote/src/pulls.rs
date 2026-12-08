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
use crate::dispatch::{dispatch, workflow_files, Dispatch, JobSpec, Queue};
use crate::gitcli::Git;
use crate::record::Key;
use crate::storage::Storage;
use commonty_ci_core::trigger::SecretMode;
use commonty_ci_workflow::event::{Event, Repo};
use commonty_git_core::collab::{Access, Fold, Kind, Rung, Verdict};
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
    /// someone with Write approved this revision, and it stands
    pub approved: bool,
}

fn commit(b: &[u8]) -> Option<String> {
    (b.len() == 20).then(|| crate::record::hex(b))
}

/// Every open pull request's newest revision
pub fn open_pulls(acc: &Access, fold: &Fold) -> Vec<Pull> {
    let mut out = Vec::new();
    for t in &fold.threads {
        if t.kind != Kind::Pull || t.state != 0 || t.merged.is_some() || t.hidden != 0 {
            continue;
        }
        let (Some(head), Some(rev)) = (&t.head, t.revisions.iter().max_by_key(|r| r.n)) else { continue };
        let (Some(head_sha), Some(base_sha)) = (commit(&rev.head), commit(&rev.base)) else { continue };
        let writer = acc.rung(&t.author) >= Rung::Write && head.fork.is_none();
        let approved = t.reviews.iter().any(|r| {
            r.rev == rev.n && r.verdict == Verdict::Approve && r.dismissed.is_none() && acc.rung(&r.author) >= Rung::Write
        });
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
        });
    }
    out
}

/// What was dispatched of each pull request: its revision, and whether its
/// jobs were let run (false: they wait for an approval)
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Seen {
    pub pulls: BTreeMap<u64, (u64, bool)>,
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
    /// not dispatched yet, or one that waited and was approved since
    pub fn due(&self, pulls: &[Pull]) -> Vec<(Pull, &'static str)> {
        let action = |p: &Pull| if p.rev == 1 { "opened" } else { "synchronize" };
        pulls
            .iter()
            .filter(|p| match self.pulls.get(&p.number) {
                None => true,
                Some((rev, _)) if *rev < p.rev => true,
                Some((rev, ran)) => *rev == p.rev && !ran && p.approved,
            })
            .map(|p| (p.clone(), action(p)))
            .collect()
    }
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
    let recs = crate::talk::load(crate::repo::area(c, repo, public).as_mut(), &owner, &rid, &signers, &served, None);
    let acc = crate::talk::access(&owner, public);
    let fold = commonty_git_core::collab::fold(&acc, &recs);
    let mut seen = Seen::load(local, repo);
    let due = seen.due(&open_pulls(&acc, &fold));
    if due.is_empty() {
        return Ok(vec![]);
    }
    local.fill(c, repo)?;
    let bare = local.bare(repo);
    let git = Git::at(&bare);
    let r = Repo { owner: local.username.clone(), name: repo.into(), default_branch: meta.default_branch.clone(), public };
    let settings = commonty_ci_workflow::Settings::default();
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
        // the head commit in this device's copy: a fork's from the site
        if let (Some((f, _)), Some(site)) = (&fork, &local.site) {
            let url = format!("{site}/{}/{}.git", f.owner, f.name);
            let _ = git.cmd().args(["fetch", "-q", "--no-tags", &url, &format!("+refs/heads/{}:refs/commonty-pulls/{}", p.head, p.number)]).output();
        }
        if !git.has(&p.head_sha) {
            eprintln!("git: {repo}: pull request #{}: its head is not here yet", p.number);
            continue;
        }
        let files = workflow_files(&bare, &p.head_sha, &settings.folder)?;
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
        };
        // the jobs that waited for this revision go: dispatched again below
        for old in queue.list() {
            if old.repo == repo && old.runs == "wait" && old.commit == p.head_sha {
                queue.take(&old.job)?;
            }
        }
        let (specs, invalid) = dispatch(&d, &files, &event, &queue)?;
        for (path, why) in invalid {
            eprintln!("git: {repo}: {path}: {why}");
        }
        let mut ran = true;
        for mut s in specs {
            ran &= s.runs != "wait";
            // a fork's jobs never hold a secret, and the box bundles the fork
            if let Some((f, k)) = &fork {
                s.fork = true;
                s.source = Some((crate::record::hex(k), f.name.clone()));
                queue.put(&s)?;
            }
            queued.push(s);
        }
        seen.pulls.insert(p.number, (p.rev, ran));
    }
    seen.save(local, repo)?;
    Ok(queued)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(number: u64, rev: u64, approved: bool) -> Pull {
        Pull {
            number, rev, title: "t".into(), draft: false, base: "main".into(), base_sha: "a".repeat(40),
            head: "x".into(), head_sha: "b".repeat(40), fork: Some(([7; 32], "fork".into())), author: [7; 32],
            writer: false, approved,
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
                who: commonty_ci_workflow::Who { writer: false, approved }, allowance_left: true, now: 1_000, actions: None,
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

    // a revision is dispatched once; one that waited is dispatched again
    // once approved, and never again after it ran
    #[test]
    fn each_revision_once_and_a_waiting_one_again_when_approved() {
        let mut seen = Seen::default();
        let due = seen.due(&[pull(4, 1, false)]);
        assert_eq!(due.iter().map(|(p, a)| (p.number, *a)).collect::<Vec<_>>(), [(4, "opened")]);
        seen.pulls.insert(4, (1, false));
        assert!(seen.due(&[pull(4, 1, false)]).is_empty());
        assert_eq!(seen.due(&[pull(4, 1, true)]).len(), 1);
        seen.pulls.insert(4, (1, true));
        assert!(seen.due(&[pull(4, 1, true)]).is_empty());
        let due = seen.due(&[pull(4, 2, false)]);
        assert_eq!(due[0].1, "synchronize");
    }
}

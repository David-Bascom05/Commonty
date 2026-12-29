// The dispatcher (docs/design/ci.md, Triggers): on the owner's device, an
// event (a push of a branch or tag, a cron line coming due, a pull request's
// records, the Run button) becomes the jobs its workflows ask for, each a
// JobSpec in the device's CI queue (`<app dir>/ci/queue/<job>.json`). The
// app's job sender (docs/design/ci.md, Carrying a private job) takes specs
// from the queue, picks one of the owner's boxes, writes the job's delivery
// and source to storage and sends the notice; the dispatcher never holds a
// box's key or a secret. Workflows are read from the event's commit in the
// device's own mirror of the repository, with git.

use crate::gitcli::Git;
use commonty_ci_core::trigger::{SecretMode, TriggerDecision};
use commonty_ci_workflow::{
    context::Context,
    event::{Event, Repo, ZERO},
    plan, workflow_paths, Facts, Planned, Settings, Who,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// One job, ready for the sender
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobSpec {
    /// hex SHA-256 of what makes it this job (job_id)
    pub job: String,
    pub repo: String,
    pub public: bool,
    /// the commit the job checks out
    pub commit: String,
    pub workflow: String,
    pub workflow_digest: String,
    pub workflow_name: String,
    pub job_name: String,
    pub needs: Vec<String>,
    pub runs_on: Vec<String>,
    /// the runner image the labels name (images.rs), if any does
    pub image: Option<String>,
    pub environment: Option<String>,
    pub oidc: bool,
    pub audiences: Vec<String>,
    /// the job runs virtual machines of its own (images::needs_kvm)
    #[serde(default)]
    pub kvm: bool,
    pub event: String,
    pub branch: String,
    /// "owner-hardware" or "any-box"; "wait" for a stranger's pull request
    pub runs: String,
    /// "none", "broker", "owner-hardware" or "unrestricted"
    pub secrets: String,
    pub context: Context,
    pub run_id: u64,
    pub queued: u64,
    /// the repository's action lock, signed by the device: every `uses:`
    /// the job runs, pinned (actions.rs); the job's input carries it
    #[serde(default)]
    pub actions: Option<commonty_ci_workflow::actions::Lock>,
    /// a pull request from a fork: no secret ever (pulls.rs)
    #[serde(default)]
    pub fork: bool,
    /// where its source is when not this repository: the fork's storage
    /// space (hex) and repository
    #[serde(default)]
    pub source: Option<(String, String)>,
    /// the pull request it is for
    #[serde(default)]
    pub pull: Option<u64>,
    /// the leg's name as GitHub shows it (`test (linux)`)
    #[serde(default)]
    pub name: Option<String>,
    /// what the job cannot work out itself: `needs`, its `matrix`, `inputs`
    #[serde(default)]
    pub resolved: Option<commonty_ci_workflow::graph::Resolved>,
    #[serde(default)]
    pub timeout_minutes: Option<u64>,
    /// the run it is part of (runs.rs); None for one waiting for approval
    #[serde(default)]
    pub run_key: Option<String>,
    /// the run's name when every device gives it the same one (`Dispatch::once`):
    /// its jobs are then named from it, so a second device's are the same jobs
    #[serde(default)]
    pub once: Option<String>,
}

pub fn job_id(repo: &str, commit: &str, workflow: &str, job: &str, event: &str, run_id: u64) -> String {
    let mut h = Sha256::new();
    for part in [repo, commit, workflow, job, event, &run_id.to_string()] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part.as_bytes());
    }
    crate::record::hex(&h.finalize())
}

fn decision_words(d: TriggerDecision) -> (String, String) {
    use commonty_ci_core::trigger::{RunsOn, Secrets};
    match d {
        TriggerDecision::Wait => ("wait".into(), "none".into()),
        TriggerDecision::Run(place, secrets) => (
            match place {
                RunsOn::AnyBox => "any-box",
                RunsOn::OwnerHardware => "owner-hardware",
            }
            .into(),
            match secrets {
                Secrets::None => "none",
                Secrets::Broker => "broker",
                Secrets::OwnerHardware => "owner-hardware",
                Secrets::Unrestricted => "unrestricted",
            }
            .into(),
        ),
    }
}

/// The workflow files at `commit` in the mirror: `<folder>/workflows/*.yml`
pub fn workflow_files(bare: &Path, commit: &str, folder: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    if !commit.bytes().all(|b| b.is_ascii_hexdigit()) || commit.len() != 40 {
        return Err("not a commit id".into());
    }
    let git = Git::at(bare);
    let out = git
        .cmd()
        .args(["ls-tree", "-r", "-z", "--name-only", commit, "--", &format!("{folder}/workflows/")])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("git ls-tree: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let names: Vec<String> = out
        .stdout
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .filter_map(|n| String::from_utf8(n.to_vec()).ok())
        .collect();
    let mut files = Vec::new();
    for path in workflow_paths(folder, &names) {
        let blob = git
            .cmd()
            .args(["cat-file", "blob", &format!("{commit}:{path}")])
            .output()
            .map_err(|e| e.to_string())?;
        if blob.status.success() && blob.stdout.len() <= 1 << 20 {
            files.push((path, blob.stdout));
        }
    }
    Ok(files)
}

/// The files a push changed; None when not known (a new ref, a force-push
/// git cannot diff, or more than GitHub reads)
pub fn changed_files(bare: &Path, before: &str, after: &str) -> Option<Vec<String>> {
    if before == ZERO || after == ZERO {
        return None;
    }
    let out = Git::at(bare).cmd().args(["diff", "-z", "--name-only", before, after]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let files: Vec<String> = out
        .stdout
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .filter_map(|n| String::from_utf8(n.to_vec()).ok())
        .collect();
    (files.len() <= commonty_ci_workflow::event::MOST_CHANGED).then_some(files)
}

/// The account's minutes left on other people's boxes this month, as the
/// app last read them from the controller (`allowance`), beside the queue
#[derive(Serialize, Deserialize)]
struct Allowance {
    left: u64,
    at: u64,
}

/// How long a reading of the allowance stands: older, jobs stay on the
/// owner's own hardware until the app reads it again
pub const ALLOWANCE_FOR: u64 = 3600;

pub fn save_allowance(app_dir: &Path, left: u64, at: u64) -> Result<(), String> {
    let dir = app_dir.join("ci");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(".allowance.part");
    std::fs::write(&tmp, serde_json::to_vec(&Allowance { left, at }).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join("allowance.json")).map_err(|e| e.to_string())
}

/// Whether the account has minutes left on other people's boxes, by the
/// app's last reading; false when there is none, or it is old
pub fn allowance_left(app_dir: &Path, now: u64) -> bool {
    std::fs::read(app_dir.join("ci").join("allowance.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Allowance>(&b).ok())
        .is_some_and(|a| a.left > 0 && a.at <= now.saturating_add(60) && now.saturating_sub(a.at) <= ALLOWANCE_FOR)
}

/// Whether a public job may still go to anyone's box: its repository public
/// now (it may have gone private since the job was queued), and its commit
/// reachable from the repository's tips as they are now
pub fn sendable(c: &mut dyn crate::storage::Storage, local: &crate::app::Local, repo: &str, commit: &str) -> Result<bool, String> {
    sendable_from(c, local, repo, commit, None)
}

/// The same for a job of a fork's pull request (`fork_pull`): the repository
/// public now, and the commit exactly the fork branch's head as fetched for
/// that pull request (pulls.rs); the box checks it is on the fork's tips
pub fn sendable_from(c: &mut dyn crate::storage::Storage, local: &crate::app::Local, repo: &str, commit: &str, fork_pull: Option<u64>) -> Result<bool, String> {
    let _use = crate::mirrors::using();
    if !commit.bytes().all(|b| b.is_ascii_hexdigit()) || commit.len() != 40 {
        return Ok(false);
    }
    // what the boxes hold now, not what this device last saw
    if let Err(e) = c.sync() {
        return Err(format!("not synced: {e}"));
    }
    if !crate::repo::reached_all(c) {
        return Err("what the boxes hold now is not known".into());
    }
    let (meta, public) = crate::repo::locate(c, repo);
    if meta.is_none() || !public {
        return Ok(false);
    }
    if let Some(n) = fork_pull {
        return Ok(crate::pulls::fork_head_is(local, repo, n, commit));
    }
    let (_, refs) = local.fill(c, repo)?;
    let git = Git::at(&local.bare(repo));
    if !git.has(commit) {
        return Ok(false);
    }
    for tip in refs.values() {
        if git.is_ancestor(commit, tip).unwrap_or(false) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub struct Queue {
    dir: PathBuf,
}

impl Queue {
    pub fn at(app_dir: &Path) -> Queue {
        Queue { dir: app_dir.join("ci").join("queue") }
    }

    pub fn put(&self, spec: &JobSpec) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(format!(".{}.part", spec.job));
        std::fs::write(&tmp, serde_json::to_vec_pretty(spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.dir.join(format!("{}.json", spec.job))).map_err(|e| e.to_string())
    }

    /// Every spec waiting, oldest first
    pub fn list(&self) -> Vec<JobSpec> {
        let mut out: Vec<JobSpec> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
            .collect();
        out.sort_by_key(|s| (s.queued, s.run_id, s.job_name.clone()));
        out
    }

    /// The runs these jobs are legs of
    pub fn runs(&self) -> crate::runs::Runs {
        crate::runs::Runs::at(self.dir.parent().and_then(Path::parent).unwrap_or(&self.dir))
    }

    /// The sender took it
    pub fn take(&self, job: &str) -> Result<(), String> {
        if job.len() != 64 || !job.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("not a job id".into());
        }
        match std::fs::remove_file(self.dir.join(format!("{job}.json"))) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

pub struct Dispatch<'a> {
    pub repo: &'a Repo,
    pub settings: &'a Settings,
    pub account_mode: SecretMode,
    pub who: Who,
    /// the owner's month on other people's boxes has minutes left
    /// (allowance_left: the controller's `allowance`, as the app read it)
    pub allowance_left: bool,
    pub now: u64,
    /// the action lock the jobs carry, signed
    pub actions: Option<&'a commonty_ci_workflow::actions::Lock>,
    /// the pull request the jobs are for
    pub pull: Option<PullSource>,
    /// a run due once however many devices raise it (a schedule's time):
    /// its name, the same on each of them
    pub once: Option<&'a str>,
    /// one leg run again, by its name (runs.rs, `start`)
    pub job: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullSource {
    pub number: u64,
    /// its source when a fork's: the fork's storage space (hex) and repository
    pub fork: Option<(String, String)>,
}

/// The jobs `event` makes, from the workflow files at its commit; queued.
/// Invalid workflows come back with why, as GitHub lists them.
/// The jobs queued, and the workflows that could not be read with why
pub type Dispatched = (Vec<JobSpec>, Vec<(String, String)>);

pub fn dispatch(d: &Dispatch, files: &[(String, Vec<u8>)], event: &Event, queue: &Queue) -> Result<Dispatched, String> {
    let run_id = d.now * 1000 + (u64::from(event.sha.as_bytes()[0]) % 1000);
    let facts = Facts {
        repo: d.repo,
        settings: d.settings,
        account_mode: d.account_mode,
        who: d.who,
        allowance_left: d.allowance_left,
        run_id,
        run_number: 1,
    };
    let p = plan(&facts, files, event);
    let images = commonty_ci_workflow::images::builtin();
    let mut specs = Vec::new();
    let mut invalid = p.invalid;
    for (path, bytes) in files {
        let mut jobs: Vec<JobSpec> = p
            .jobs
            .iter()
            .filter(|j| &j.workflow == path)
            .map(|j| spec_of(d, event, j, &images, j.context.github["run_id"].as_str().and_then(|s| s.parse().ok()).unwrap_or(run_id)))
            .collect();
        if jobs.is_empty() {
            continue;
        }
        for spec in &mut jobs {
            spec.kvm = commonty_ci_workflow::images::needs_kvm(bytes, &spec.job_name);
            if commonty_ci_workflow::images::uses_emulator(bytes, &spec.job_name) {
                (spec.image, spec.kvm) = (Some("android".into()), true);
            }
        }
        // a stranger's jobs are only listed until approved: the approval
        // dispatches them again, as a run
        if jobs.iter().all(|s| s.runs == "wait") {
            for spec in &jobs {
                queue.put(spec)?;
            }
            specs.extend(jobs);
            continue;
        }
        let on_failure = commonty_ci_workflow::graph::on_failure(bytes, d.settings.on_failure, &event.name);
        match queue.runs().start(bytes, jobs, d.job, on_failure, queue, d.now) {
            Ok(moved) => specs.extend(moved.queued),
            Err(e) => invalid.push((path.clone(), e)),
        }
    }
    Ok((specs, invalid))
}

fn spec_of(d: &Dispatch, event: &Event, j: &Planned, images: &[commonty_ci_workflow::images::Image], run_id: u64) -> JobSpec {
    let (runs, secrets) = decision_words(j.decision);
    // one run a workflow
    let once = d.once.map(|name| job_id(name, "", &j.workflow, "", "once", 0));
    let job = match &once {
        Some(run) => job_id(run, "", &j.workflow, &j.job, "once", 0),
        None => job_id(&d.repo.name, &event.sha, &j.workflow, &j.job, &event.name, run_id),
    };
    JobSpec {
        job,
        once,
        repo: d.repo.name.clone(),
        public: d.repo.public,
        commit: event.sha.clone(),
        workflow: j.workflow.clone(),
        workflow_digest: j.workflow_digest.clone(),
        workflow_name: j.workflow_name.clone(),
        job_name: j.job.clone(),
        needs: j.needs.clone(),
        runs_on: j.runs_on.clone(),
        image: commonty_ci_workflow::images::pick(images, &j.runs_on).map(|i| i.name.clone()),
        environment: j.environment.clone(),
        oidc: j.oidc,
        audiences: j.audiences.clone(),
        kvm: false,
        event: event.name.clone(),
        branch: event.ref_name(),
        runs,
        secrets,
        context: j.context.clone(),
        run_id,
        queued: d.now,
        actions: d.actions.cloned(),
        fork: event.fork || d.pull.as_ref().is_some_and(|p| p.fork.is_some()),
        source: d.pull.as_ref().and_then(|p| p.fork.clone()),
        pull: d.pull.as_ref().map(|p| p.number),
        name: None,
        resolved: None,
        timeout_minutes: None,
        run_key: None,
    }
}

/// The run's assignment to the box the sender picked, for the device to sign
/// (`Assignment::sign_with` with its key) and send with the job; the box's
/// check carries it (checks.rs)
pub fn assignment(spec: &JobSpec, owner: &str, runner_key: &str, now: u64) -> commonty_ci_workflow::checks::Assignment {
    commonty_ci_workflow::checks::Assignment {
        repository: format!("{owner}/{}", spec.repo),
        commit: spec.commit.clone(),
        workflow: spec.workflow.clone(),
        name: spec.name.clone().unwrap_or_else(|| spec.job_name.clone()),
        run_id: spec.run_id,
        attempt: 1,
        runner: runner_key.into(),
        issued: now,
        assigner: String::new(),
        sig: String::new(),
    }
}

/// The push events of a push's refs that went through: (ref, before, after)
pub fn push_events(repo: &Repo, updated: &[(String, String, String)], bare: &Path, actor: &str) -> Vec<Event> {
    updated
        .iter()
        .filter(|(r, _, after)| (r.starts_with("refs/heads/") || r.starts_with("refs/tags/")) && after != ZERO)
        .map(|(r, before, after)| {
            let changed = if r.starts_with("refs/heads/") { changed_files(bare, before, after) } else { None };
            Event::push(repo, r, before, after, false, actor, changed, vec![])
        })
        .collect()
}

/// The cron lines of the default branch's workflows that came due in
/// (since, until]: one schedule event each, as GitHub runs them
pub fn due_schedules(repo: &Repo, default_head: &str, files: &[(String, Vec<u8>)], since: u64, until: u64) -> Vec<Event> {
    let mut out = Vec::new();
    for (path, bytes) in files {
        let Ok(w) = commonty_ci_workflow::workflow::parse(path, bytes) else { continue };
        let Some(on) = w.trigger("schedule") else { continue };
        for line in &on.crons {
            let Ok(cron) = commonty_ci_workflow::cron::Cron::parse(line) else { continue };
            // at most one run per line per tick, as GitHub skips missed ones
            if cron.next(since).is_some_and(|t| t <= until) && !out.iter().any(|e: &Event| e.cron.as_deref() == Some(line)) {
                out.push(Event::schedule(repo, default_head, line));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    #[test]
    fn a_push_queues_its_workflows_jobs() {
        let tmp = tempfile::TempDir::new().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir_all(w.join(".commonty/workflows")).unwrap();
        git(&w, &["init", "-q", "-b", "main"]);
        std::fs::write(
            w.join(".commonty/workflows/ci.yml"),
            "name: CI\non:\n  push:\n    branches: [main]\n    paths: ['src/**']\n  schedule:\n    - cron: '0 3 * * *'\njobs:\n  test:\n    runs-on: nixos\n    steps: [{run: make}]\n",
        )
        .unwrap();
        std::fs::write(w.join("README.md"), "x").unwrap();
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-q", "-m", "one"]);
        let one = git(&w, &["rev-parse", "HEAD"]);
        std::fs::create_dir_all(w.join("src")).unwrap();
        std::fs::write(w.join("src/a.rs"), "fn main() {}").unwrap();
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-q", "-m", "two"]);
        let two = git(&w, &["rev-parse", "HEAD"]);
        let bare = tmp.path().join("bare.git");
        git(tmp.path(), &["clone", "-q", "--bare", w.to_str().unwrap(), bare.to_str().unwrap()]);

        let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: true };
        let files = workflow_files(&bare, &two, ".commonty").unwrap();
        assert_eq!(files.len(), 1);
        let settings = Settings::default();
        let d = Dispatch { repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer: true, approved: false }, allowance_left: false, now: 1_000, actions: None, pull: None, once: None, job: None };
        let queue = Queue::at(tmp.path());
        // README only: the paths filter skips it
        let events = push_events(&repo, &[("refs/heads/main".into(), one.clone(), one.clone())], &bare, "ann");
        let (none, _) = dispatch(&d, &workflow_files(&bare, &one, ".commonty").unwrap(), &events[0], &queue).unwrap();
        assert!(none.is_empty());
        let events = push_events(&repo, &[("refs/heads/main".into(), one.clone(), two.clone())], &bare, "ann");
        let (specs, invalid) = dispatch(&d, &files, &events[0], &queue).unwrap();
        assert!(invalid.is_empty());
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].runs, "owner-hardware");
        assert_eq!(specs[0].image.as_deref(), Some("nixos"));
        assert_eq!(specs[0].commit, two);
        assert_eq!(specs[0].context.github["repository"], "ann/tool");
        assert_eq!(queue.list(), specs);
        queue.take(&specs[0].job).unwrap();
        assert!(queue.list().is_empty());
        // a deleted branch makes no event
        assert!(push_events(&repo, &[("refs/heads/x".into(), two.clone(), ZERO.into())], &bare, "ann").is_empty());
        // the allowance as the app read it: minutes left and fresh, or nothing
        assert!(!allowance_left(tmp.path(), 5_000));
        save_allowance(tmp.path(), 940, 5_000).unwrap();
        assert!(allowance_left(tmp.path(), 5_000 + ALLOWANCE_FOR));
        assert!(!allowance_left(tmp.path(), 5_001 + ALLOWANCE_FOR));
        save_allowance(tmp.path(), 0, 5_000).unwrap();
        assert!(!allowance_left(tmp.path(), 5_000));
        // with minutes left a public repository's push goes to any box
        save_allowance(tmp.path(), 940, 1_000).unwrap();
        let public = Dispatch { allowance_left: allowance_left(tmp.path(), 1_000), pull: None, ..d };
        let (any, _) = dispatch(&public, &files, &events[0], &queue).unwrap();
        assert_eq!(any[0].runs, "any-box");
        queue.take(&any[0].job).unwrap();
        // the schedule comes due once a day at 03:00 UTC
        let day = 1_796_601_600;
        let due = due_schedules(&repo, &two, &files, day, day + 4 * 3600);
        assert_eq!(due.len(), 1);
        assert!(due_schedules(&repo, &two, &files, day + 4 * 3600, day + 5 * 3600).is_empty());
        let (scheduled, _) = dispatch(&d, &files, &due[0], &queue).unwrap();
        assert_eq!(scheduled[0].event, "schedule");
    }
}

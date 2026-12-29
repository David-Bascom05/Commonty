// A workflow run on the owner's device (docs/design/ci.md, Jobs that depend
// on jobs): the workflow's jobs as a graph (commonty_ci_workflow::graph),
// queued for the sender one leg at a time, as the jobs before them finish.
// Kept beside the queue (`<app dir>/ci/runs/<key>.json`) until its last job
// is done. A job's outputs come back from the box that ran it, which may be
// anyone's for a public repository: they only fill in values (never an
// expression, resolve.rs), and never change who may run a job or with what
// secrets, which the trigger rules settled when the event was dispatched.

use crate::dispatch::{job_id, JobSpec, Queue};
use commonty_ci_workflow::expr::Contexts;
use commonty_ci_workflow::graph::{Concurrency, Conclusion, Graph, JobState, OnFailure, Progress, Ready, Resolved};
use commonty_ci_workflow::images;
use commonty_ci_workflow::report::{Report, FILE, FOLDER, MOST_REPORT};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    /// the workflow file as it was at the run's commit
    source: String,
    /// each job as the dispatcher made it, by id
    jobs: BTreeMap<String, JobSpec>,
    progress: Progress,
    /// the legs queued and not done: job id as queued -> (job, leg)
    out: BTreeMap<String, (String, usize)>,
    /// the failed job as its check names it, once one that counts has
    #[serde(default)]
    failed_name: Option<String>,
    /// the leg that failed by a step and still runs its clean-up
    #[serde(default)]
    failing: Option<String>,
    /// legs, as their checks name them, that already passed on this commit
    #[serde(default)]
    proven: BTreeSet<String>,
    /// the one leg run again, by its name: of its job only that leg runs,
    /// unless others need the job
    #[serde(default, skip_serializing_if = "Option::is_none")]
    only: Option<String>,
    /// the workflow's `concurrency`, and when the run took its place in it
    #[serde(default)]
    group: Option<Concurrency>,
    #[serde(default)]
    since: u64,
    /// the queued legs that are in a job's group, and since when
    #[serde(default)]
    groups: BTreeMap<String, (Concurrency, u64)>,
    /// legs on a box that a newer one of their group replaced
    #[serde(default)]
    dropped: BTreeSet<String>,
    /// the environments the owner approved this run for
    #[serde(default)]
    approved: BTreeSet<String>,
    /// queued legs nothing can be sent to: they hold no group
    #[serde(default)]
    never: BTreeSet<String>,
}

// A leg no box is ever given (ci.rs's goes_home and goes_public)
fn can_run(spec: &JobSpec) -> bool {
    let public = spec.public && spec.runs == "any-box" && spec.secrets == "none";
    spec.runs != "wait" && !spec.oidc && (spec.image.is_some() || public)
}

// who holds a place in a concurrency group
#[derive(Clone, PartialEq)]
enum Holder {
    Run(String),
    Leg(String, String),
}

struct Place {
    since: u64,
    cancel: bool,
    /// cancelled already, and only here while its boxes stop
    ending: bool,
    holder: Holder,
}

/// What a finished job moved
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    /// jobs queued now
    pub queued: Vec<JobSpec>,
    /// queued or running jobs to stop (`fail-fast`, or a stop at the first
    /// failure), by job id
    pub cancel: Vec<String>,
    /// jobs that never start because the run stopped
    pub stopped: Vec<JobSpec>,
    /// the failed job's name, when the run stops the others for it
    pub because: Option<String>,
    /// the whole run's result, once its last job is done
    pub finished: Option<Conclusion>,
}

/// A run still going, as everything that shows or gates on it reads it: it
/// has failed once a job that counts has, whatever still runs
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Live {
    pub repo: String,
    pub commit: String,
    pub workflow: String,
    /// the failed job's name
    pub failed: Option<String>,
    pub running: usize,
    pub by: crate::starts::By,
}

impl Live {
    pub fn words(&self) -> String {
        match (&self.failed, self.running) {
            (None, _) => "running".into(),
            (Some(_), 0) => "failed".into(),
            (Some(_), n) => format!("failed, {n} still running"),
        }
    }
}

/// What a repository's run list starts with, neither of them a run with a
/// record: the workflow files that could not start, then the runs still going
pub fn cards(dir: &std::path::Path, repo: &str) -> Vec<serde_json::Value> {
    let queue = crate::dispatch::Queue::at(dir);
    let runs = queue.runs();
    let mut held = BTreeSet::new();
    let unreadable = queue
        .list()
        .into_iter()
        .filter(|s| s.repo == repo && runs.unreadable(s) && held.insert(s.run_key.clone()))
        .map(|s| serde_json::json!({ "commit": s.commit, "workflow": s.workflow, "job": null, "conclusion": "failed, this run's record on this device cannot be read, so it is not sent", "live": true }))
        .collect::<Vec<_>>();
    let mistakes = runs
        .mistakes()
        .unwrap_or_else(|e| {
            eprintln!("git: {repo}: the workflows that could not start are not listed: {e}");
            Vec::new()
        })
        .into_iter()
        .rev()
        .filter(|m| m.repo == repo)
        .map(|m| serde_json::json!({ "commit": m.commit, "workflow": m.workflow, "job": null, "conclusion": INVALID, "why": m.why, "live": true }));
    let going = runs
        .live(repo)
        .into_iter()
        .map(|l| serde_json::json!({ "commit": l.commit, "workflow": l.workflow, "job": l.failed, "conclusion": l.words(), "live": true, "by": l.by }));
    mistakes.chain(going).chain(unreadable).collect()
}

/// The conclusion of a workflow file that could not start
pub const INVALID: &str = "invalid";

/// A workflow file that could not start, and why: in the run list until its
/// branch is looked at again
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mistake {
    pub repo: String,
    /// github.ref of the event that read it
    pub reference: String,
    pub commit: String,
    pub workflow: String,
    pub why: String,
}

const MISTAKES: &str = "mistakes.json";
const MOST_MISTAKES: usize = 50;
// a reason may quote the file
const MOST_WHY: usize = 500;

// a branch stays until it is pushed or deleted; a tag, a pull request and a
// queue's candidate have no such later moment
fn lasts(reference: &str) -> bool {
    reference.starts_with("refs/heads/") && !reference.starts_with("refs/heads/queue/")
}

/// A run that failed, kept for the notification
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub repo: String,
    pub commit: String,
    pub workflow: String,
    pub job: String,
    pub at: u64,
}

const NOTICES: &str = "failed.json";
const MOST_NOTICES: usize = 50;

pub struct Runs {
    dir: PathBuf,
}

fn key_ok(key: &str) -> Result<(), String> {
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("not a run key".into());
    }
    Ok(())
}

/// The contexts a job's `if:`, matrix and names are read with
fn contexts(spec: &JobSpec) -> Contexts {
    let mut c = Contexts::default();
    let inputs = spec.context.github["event"]["inputs"].as_object().cloned().unwrap_or_default();
    c.set("github", spec.context.github.clone());
    c.set("inputs", serde_json::Value::Object(inputs));
    c.set("vars", serde_json::json!({}));
    c
}

/// `inputs` keeps a boolean or a number as one, as on GitHub
/// (`github.event.inputs` holds them as text)
fn typed_inputs(c: &mut Contexts, source: &str) {
    use commonty_ci_workflow::workflow::InputKind;
    let Ok(w) = commonty_ci_workflow::workflow::parse("run.yml", source.as_bytes()) else { return };
    let (Some(on), Some(serde_json::Value::Object(mut inputs))) = (w.trigger("workflow_dispatch"), c.roots.get("inputs").cloned()) else { return };
    for i in &on.inputs {
        let Some(given) = inputs.get(&i.name).and_then(|v| v.as_str()) else { continue };
        let typed = match i.kind {
            InputKind::Boolean => Some(serde_json::Value::Bool(given == "true")),
            InputKind::Number => given.parse::<serde_json::Number>().ok().map(serde_json::Value::Number),
            _ => None,
        };
        if let Some(v) = typed {
            inputs.insert(i.name.clone(), v);
        }
    }
    c.set("inputs", serde_json::Value::Object(inputs));
}

/// The id of one leg of a job
fn leg_id(spec: &JobSpec, leg: usize) -> String {
    if leg == 0 {
        return spec.job.clone();
    }
    // '#' is in no job id, so no job's name is another's leg
    let leg = format!("{}#{leg}", spec.job_name);
    match &spec.once {
        Some(run) => job_id(run, "", &spec.workflow, &leg, "once", 0),
        None => job_id(&spec.repo, &spec.commit, &spec.workflow, &leg, &spec.event, spec.run_id),
    }
}

/// A run still going, job by job (runpage.rs)
pub struct Going {
    pub source: String,
    pub failed: bool,
    pub cancelled: bool,
    /// when it was dispatched: a record from before is an earlier attempt's
    pub began: u64,
    pub by: crate::starts::By,
    /// one job run again: what it does not take is as the records say
    pub part: bool,
    pub jobs: Vec<GoingJob>,
}

pub struct GoingJob {
    pub id: String,
    /// "waiting", "skipped", "stopped", "invalid", or "legs"
    pub state: &'static str,
    pub why: Option<String>,
    pub legs: Vec<GoingLeg>,
}

pub struct GoingLeg {
    /// the leg's job id, as queued
    pub job: String,
    pub name: String,
    /// "waiting" (for a place beside the others of its matrix), "queued",
    /// "running", or how it ended
    pub state: &'static str,
}

/// The spec of one leg of a job that may start
fn leg_spec(run: &Run, key: &str, ready: &Ready, now: u64) -> Result<JobSpec, String> {
    let mut spec = run.jobs.get(&ready.job).cloned().ok_or("a job the run does not have")?;
    spec.job = leg_id(&spec, ready.leg);
    spec.runs_on = ready.runs_on.clone();
    spec.image = images::pick(&images::builtin(), &ready.runs_on).map(|i| i.name.clone());
    spec.environment = ready.environment.clone();
    spec.timeout_minutes = ready.timeout_minutes;
    spec.name = Some(ready.name.clone());
    spec.resolved = (ready.resolved != Resolved::default()).then(|| ready.resolved.clone());
    spec.run_key = Some(key.to_string());
    spec.queued = now;
    Ok(spec)
}

impl Runs {
    /// The owner lets this run's jobs into an environment (environments.rs)
    pub fn approve(&self, key: &str, environment: &str) -> Result<(), String> {
        let mut run = self.load(key)?.ok_or("no such run waiting")?;
        run.approved.insert(environment.to_ascii_lowercase());
        self.save(key, &run)
    }

    /// Whether the owner approved the job's run for the environment it names
    pub fn approved(&self, spec: &JobSpec) -> Result<bool, String> {
        let (Some(key), Some(environment)) = (&spec.run_key, &spec.environment) else { return Ok(false) };
        Ok(self.load(key)?.is_some_and(|r| r.approved.contains(&environment.to_ascii_lowercase())))
    }

    pub fn at(app_dir: &Path) -> Runs {
        Runs { dir: app_dir.join("ci").join("runs") }
    }

    fn path(&self, key: &str) -> Result<PathBuf, String> {
        key_ok(key)?;
        Ok(self.dir.join(format!("{key}.json")))
    }

    fn load(&self, key: &str) -> Result<Option<Run>, String> {
        match std::fs::read(self.path(key)?) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, key: &str, run: &Run) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(format!(".{key}.part"));
        std::fs::write(&tmp, serde_json::to_vec(run).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.path(key)?).map_err(|e| e.to_string())
    }

    fn artifacts(&self, key: &str) -> Result<PathBuf, String> {
        key_ok(key)?;
        Ok(self.dir.with_file_name("artifacts").join(key))
    }

    /// Keeps what a job uploaded for the jobs after it, while its run is
    /// going: regular files under their artifact's folder, nothing else
    pub fn keep_artifacts(&self, spec: &JobSpec, tar: &[u8]) -> Result<(), String> {
        let Some(key) = &spec.run_key else { return Ok(()) };
        if self.load(key)?.is_none() {
            return Ok(());
        }
        let dir = self.artifacts(key)?;
        let mut archive = tar::Archive::new(tar);
        for entry in archive.entries().map_err(|e| e.to_string())? {
            let mut entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path().map_err(|e| e.to_string())?.into_owned();
            let parts: Vec<_> = path.components().filter(|c| *c != std::path::Component::CurDir).collect();
            let plain = parts.len() > 1
                && parts.iter().all(|c| matches!(c, std::path::Component::Normal(n) if !n.eq_ignore_ascii_case(".git")))
                && parts[0].as_os_str() != FOLDER;
            if !plain || !entry.header().entry_type().is_file() {
                continue;
            }
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            entry.unpack_in(&dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The kept artifacts as a commit in the repository at `bare`
    pub fn artifacts_commit(&self, spec: &JobSpec, bare: &Path) -> Result<Option<String>, String> {
        let Some(key) = &spec.run_key else { return Ok(None) };
        let dir = self.artifacts(key)?;
        if !dir.is_dir() {
            return Ok(None);
        }
        let index = self.dir.with_file_name("artifacts").join(format!(".{key}.index"));
        let git = |args: &[&str]| -> Result<String, String> {
            let o = std::process::Command::new("git")
                .arg("--git-dir")
                .arg(bare)
                .arg("--work-tree")
                .arg(&dir)
                .args(["-c", "core.autocrlf=false", "-c", "core.hooksPath=/dev/null"])
                .args(args)
                .current_dir(&dir)
                .env("GIT_INDEX_FILE", &index)
                .env("GIT_AUTHOR_NAME", "commonty")
                .env("GIT_AUTHOR_EMAIL", "ci@commonty.invalid")
                .env("GIT_COMMITTER_NAME", "commonty")
                .env("GIT_COMMITTER_EMAIL", "ci@commonty.invalid")
                .output()
                .map_err(|e| e.to_string())?;
            if !o.status.success() {
                return Err(String::from_utf8_lossy(&o.stderr).into_owned());
            }
            Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
        };
        let _ = std::fs::remove_file(&index);
        let made = git(&["add", "-A", "-f", "."])
            .and_then(|_| git(&["write-tree"]))
            .and_then(|tree| git(&["commit-tree", &tree, "-m", "the run's artifacts"]));
        let _ = std::fs::remove_file(&index);
        made.map(Some)
    }

    /// Queues what may start now and keeps the run; the queue is written
    /// first, so a stop in between queues the same jobs again, not none
    fn advance(&self, key: &str, graph: &Graph, mut run: Run, queue: &Queue, now: u64) -> Result<Moved, String> {
        let first = run.jobs.values().next().ok_or("a run of no job")?.clone();
        let mut base = contexts(&first);
        typed_inputs(&mut base, &run.source);
        let mut moved = Moved::default();
        let before: Vec<String> = run.progress.jobs.iter().filter(|(_, s)| **s == JobState::Stopped).map(|(j, _)| j.clone()).collect();
        loop {
            let mut passed = false;
            for ready in graph.advance(&mut run.progress, &base)? {
                if run.proven.contains(&ready.name) && !graph.needed(&ready.job) {
                    run.progress.report(&ready.job, ready.leg, Conclusion::Success, BTreeMap::new())?;
                    passed = true;
                    continue;
                }
                if let Some(only) = &run.only {
                    let one = graph.again(only)?.is_some_and(|(job, _)| job == ready.job) && !graph.needed(&ready.job);
                    if one && ready.name != *only {
                        run.progress.report(&ready.job, ready.leg, Conclusion::Skipped, BTreeMap::new())?;
                        passed = true;
                        continue;
                    }
                }
                let mut spec = leg_spec(&run, key, &ready, now)?;
                // a job after others may download what they uploaded; which
                // commit holds it is the sender's to say
                if let Some(r) = spec.resolved.as_mut().filter(|r| !r.needs.is_empty()) {
                    if self.artifacts(key)?.is_dir() {
                        r.artifacts = Some(String::new());
                    }
                }
                queue.put(&spec)?;
                if !can_run(&spec) {
                    run.never.insert(spec.job.clone());
                }
                if let Some(g) = ready.concurrency.clone() {
                    run.groups.insert(spec.job.clone(), (g, self.next()?));
                }
                run.out.insert(spec.job.clone(), (ready.job.clone(), ready.leg));
                moved.queued.push(spec);
            }
            if !passed {
                break;
            }
        }
        // said once, the moment it is so
        if let Some(job) = run.progress.failed.clone() {
            if !self.noticed(&first) {
                let name = run.failed_name.get_or_insert(job).clone();
                self.notice(&first, &name, now)?;
            }
        }
        if run.progress.stop_on_failure {
            moved.because = run.failed_name.clone();
        }
        for (id, state) in &run.progress.jobs {
            if *state == JobState::Stopped && !before.contains(id) {
                moved.stopped.extend(run.jobs.get(id).cloned());
            }
        }
        for (job, leg) in graph.to_cancel(&run.progress)? {
            moved.cancel.extend(run.out.iter().filter(|(_, at)| **at == (job.clone(), leg)).map(|(id, _)| id.clone()));
        }
        moved.finished = graph.conclusion(&run.progress)?;
        let path = self.path(key)?;
        if moved.finished.is_some() {
            let _ = std::fs::remove_dir_all(self.artifacts(key)?);
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        } else {
            self.save(key, &run)?;
        }
        Ok(moved)
    }

    /// One workflow's jobs for one event (`specs`, as the dispatcher made
    /// them): the ones that need nothing are queued. `only`: one leg run
    /// again, with what `Graph::again` says it takes
    pub fn start(&self, source: &[u8], specs: Vec<JobSpec>, only: Option<&str>, on_failure: OnFailure, queue: &Queue, now: u64) -> Result<Moved, String> {
        let first = specs.first().ok_or("a run of no job")?;
        let key = first.once.clone().unwrap_or_else(|| job_id(&first.repo, &first.commit, &first.workflow, "", &first.event, first.run_id));
        let graph = Graph::parse(source)?;
        let mut progress = Progress { stop_on_failure: on_failure == OnFailure::Stop, ..graph.start()? };
        if let Some(leg) = only {
            let (_, takes) = graph.again(leg)?.ok_or("no such job in this workflow")?;
            for (_, state) in progress.jobs.iter_mut().filter(|(id, _)| !takes.contains(*id)) {
                *state = JobState::Skipped;
            }
        }
        let run = Run {
            source: String::from_utf8(source.to_vec()).map_err(|_| "the workflow is not text")?,
            progress,
            jobs: specs.into_iter().map(|s| (s.job_name.clone(), s)).collect(),
            out: BTreeMap::new(),
            failed_name: None,
            failing: None,
            proven: BTreeSet::new(),
            only: only.map(String::from),
            group: None,
            since: self.next()?,
            groups: BTreeMap::new(),
            dropped: BTreeSet::new(),
            approved: BTreeSet::new(),
            never: BTreeSet::new(),
        };
        let mut run = run;
        let base = contexts(run.jobs.values().next().ok_or("a run of no job")?);
        run.group = graph.concurrency(&base)?;
        let repo = run.jobs.values().next().ok_or("a run of no job")?.repo.clone();
        let mut moved = self.advance(&key, &graph, run, queue, now)?;
        self.settle(&repo, &mut moved, queue, now)?;
        Ok(moved)
    }

    // places in concurrency groups are taken in this order
    fn next(&self) -> Result<u64, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        // beside the runs, not among them: that folder is empty when none go on
        let file = self.dir.with_file_name("order");
        let kept = commonty_storage::kept::read(&file).unwrap_or_else(|e| {
            eprintln!("git: CI: the order of groups cannot be read, counted again: {e}");
            None
        });
        let kept = kept.and_then(|b| std::str::from_utf8(&b).ok()?.trim().parse::<u64>().ok());
        // none, or one that cannot be read: after every place there is
        let last = kept.unwrap_or_else(|| {
            let places = |r: &Run| r.groups.values().map(|(_, since)| *since).chain([r.since]).max().unwrap_or(0);
            self.all().iter().map(|(_, r)| places(r)).max().unwrap_or(0)
        });
        let next = last + 1;
        let beside = self.dir.with_file_name("");
        commonty_storage::boxes::atomic_write(&beside, "order", next.to_string().as_bytes(), None).map_err(|e| e.to_string())?;
        Ok(next)
    }

    // every run that can be read, by key: one that cannot holds nothing of
    // the others (`cards` says it for its repository)
    fn all(&self) -> Vec<(String, Run)> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => Some(entries),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("git: CI: the runs cannot be listed: {e}");
                }
                None
            }
        };
        entries
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let key = name.to_str()?.strip_suffix(".json")?;
                Some((key.to_string(), self.load(key).ok()??))
            })
            .collect()
    }

    /// Whether the run a queued job is of is kept here and cannot be read
    fn unreadable(&self, spec: &JobSpec) -> bool {
        spec.run_key.as_ref().is_some_and(|key| self.load(key).is_err())
    }

    // each group of `repo`'s runs and jobs, in the order their places were taken
    fn groups(&self, repo: &str) -> BTreeMap<String, Vec<Place>> {
        let mut out: BTreeMap<String, Vec<Place>> = BTreeMap::new();
        for (key, run) in self.all().into_iter().filter(|(_, r)| r.jobs.values().next().is_some_and(|s| s.repo == repo)) {
            let ending = run.progress.cancelled;
            // one with only legs that are never sent left holds nothing
            let stuck = !run.out.is_empty() && run.out.keys().all(|id| run.never.contains(id));
            if let Some(g) = run.group.as_ref().filter(|_| !stuck && (!ending || !run.out.is_empty())) {
                out.entry(g.group.clone()).or_default().push(Place { since: run.since, cancel: g.cancel, ending, holder: Holder::Run(key.clone()) });
            }
            for (id, (g, since)) in run.groups.iter().filter(|(id, _)| run.out.contains_key(*id) && !run.never.contains(*id)) {
                let ending = ending || run.dropped.contains(id);
                out.entry(g.group.clone()).or_default().push(Place { since: *since, cancel: g.cancel, ending, holder: Holder::Leg(key.clone(), id.clone()) });
            }
        }
        for places in out.values_mut() {
            places.sort_by_key(|p| p.since);
        }
        out
    }

    /// Whether a queued job is not to be sent yet: another has its
    /// `concurrency` group. A cancelled run's clean-up is not held back
    pub fn waits(&self, spec: &JobSpec) -> bool {
        let Some(key) = &spec.run_key else { return false };
        let run = match self.load(key) {
            Ok(Some(run)) => run,
            // over: nothing holds it; unreadable: not sent on a guess
            Ok(None) => return false,
            Err(_) => return true,
        };
        if run.progress.cancelled {
            return false;
        }
        let mine = |h: &Holder| match h {
            Holder::Run(k) => k == key,
            Holder::Leg(k, id) => k == key && *id == spec.job,
        };
        let names = [run.group.as_ref(), run.groups.get(&spec.job).map(|(g, _)| g)];
        let groups = self.groups(&spec.repo);
        let held = names.into_iter().flatten().any(|g| groups.get(&g.group).and_then(|p| p.first()).is_some_and(|first| !mine(&first.holder)));
        held
    }

    // What a group's newest makes of the others: with `cancel-in-progress`
    // all of them are cancelled; else the first keeps its place and only the
    // newest waits behind it
    fn settle(&self, repo: &str, moved: &mut Moved, queue: &Queue, now: u64) -> Result<(), String> {
        loop {
            let replaced = self.groups(repo).into_values().find_map(|places| {
                let live: Vec<&Place> = places.iter().filter(|p| !p.ending).collect();
                let (newest, older) = live.split_last()?;
                let keeps = usize::from(!newest.cancel && live.len() == places.len());
                older.get(keeps).map(|p| p.holder.clone())
            });
            let Some(holder) = replaced else { return Ok(()) };
            let (key, only) = match holder {
                Holder::Run(key) => (key, None),
                Holder::Leg(key, id) => (key, Some(id)),
            };
            let Some(mut run) = self.load(&key)? else { return Ok(()) };
            let graph = Graph::parse(run.source.as_bytes())?;
            if only.is_none() {
                run.progress.cancelled = true;
            }
            // what has not left is cancelled here; what a box has is stopped
            // by the sender (`to_stop`)
            let waiting: BTreeSet<String> = queue.list().into_iter().map(|s| s.job).collect();
            let legs: Vec<String> = run.out.keys().filter(|id| only.as_ref().is_none_or(|o| o == *id)).cloned().collect();
            for id in legs {
                if !waiting.contains(&id) {
                    if only.is_some() {
                        run.dropped.insert(id);
                    }
                    continue;
                }
                queue.take(&id)?;
                run.groups.remove(&id);
                if let Some((job, leg)) = run.out.remove(&id) {
                    run.progress.report(&job, leg, Conclusion::Cancelled, BTreeMap::new())?;
                }
            }
            let next = self.advance(&key, &graph, run, queue, now)?;
            moved.queued.extend(next.queued);
            moved.cancel.extend(next.cancel);
        }
    }

    /// The legs of `spec`'s run that already passed on its commit, by the
    /// name of their checks (what a merge queue proved, its base does not
    /// repeat): they count as passed, now or once they may start. A job that
    /// others need still runs, for its outputs and artifacts
    pub fn prove(&self, spec: &JobSpec, names: BTreeSet<String>, queue: &Queue, now: u64) -> Result<Moved, String> {
        let Some(key) = &spec.run_key else { return Ok(Moved::default()) };
        let Some(mut run) = self.load(key)? else { return Ok(Moved::default()) };
        let graph = Graph::parse(run.source.as_bytes())?;
        for queued in queue.list() {
            let named = queued.name.as_ref().unwrap_or(&queued.job_name);
            let Some((job, leg)) = run.out.get(&queued.job).cloned() else { continue };
            if names.contains(named) && !graph.needed(&job) {
                queue.take(&queued.job)?;
                run.out.remove(&queued.job);
                run.progress.report(&job, leg, Conclusion::Success, BTreeMap::new())?;
            }
        }
        run.proven = names;
        self.advance(key, &graph, run, queue, now)
    }

    /// A queued job is done: what may start now is queued. A job of no run
    /// kept here, or one already reported, moves nothing.
    pub fn report(&self, spec: &JobSpec, conclusion: Conclusion, outputs: BTreeMap<String, String>, queue: &Queue, now: u64) -> Result<Moved, String> {
        let Some(key) = &spec.run_key else { return Ok(Moved::default()) };
        if self.unreadable(spec) {
            let job = spec.name.as_ref().unwrap_or(&spec.job_name);
            self.notice(spec, &format!("{job}: the run's record on this device cannot be read, so jobs after it do not start"), now)?;
            return Ok(Moved::default());
        }
        let Some(mut run) = self.load(key)? else { return Ok(Moved::default()) };
        let Some((job, leg)) = run.out.remove(&spec.job) else { return Ok(Moved::default()) };
        if conclusion == Conclusion::Failure && run.failed_name.is_none() && Graph::parse(run.source.as_bytes())?.counts(&job) {
            run.failed_name = Some(spec.name.clone().unwrap_or_else(|| job.clone()));
        }
        // outputs too large for GitHub fail the job, and nothing of them is kept
        if run.progress.report(&job, leg, conclusion, outputs).is_err() {
            run.progress.report(&job, leg, Conclusion::Failure, BTreeMap::new())?;
        }
        run.groups.remove(&spec.job);
        run.dropped.remove(&spec.job);
        run.never.remove(&spec.job);
        let graph = Graph::parse(run.source.as_bytes())?;
        let mut moved = self.advance(key, &graph, run, queue, now)?;
        self.settle(&spec.repo, &mut moved, queue, now)?;
        Ok(moved)
    }

    /// A step of a job still running failed: the run has failed now, though
    /// the job goes on to its clean-up steps
    pub fn failing(&self, spec: &JobSpec, queue: &Queue, now: u64) -> Result<Moved, String> {
        let Some(key) = &spec.run_key else { return Ok(Moved::default()) };
        let Some(mut run) = self.load(key)? else { return Ok(Moved::default()) };
        let Some((job, _)) = run.out.get(&spec.job).cloned() else { return Ok(Moved::default()) };
        let graph = Graph::parse(run.source.as_bytes())?;
        if run.progress.failed.is_some() || !graph.counts(&job) {
            return Ok(Moved::default());
        }
        run.failed_name = Some(spec.name.clone().unwrap_or_else(|| job.clone()));
        run.progress.failed = Some(job);
        run.failing = Some(spec.job.clone());
        self.advance(key, &graph, run, queue, now)
    }

    /// Another device has this run (`JobSpec::once`): nothing of it goes on
    /// here
    pub fn leave(&self, spec: &JobSpec, queue: &Queue) -> Result<(), String> {
        let Some(key) = &spec.run_key else { return queue.take(&spec.job).map(drop) };
        for waiting in queue.list().into_iter().filter(|s| s.run_key.as_ref() == Some(key)) {
            queue.take(&waiting.job)?;
        }
        let _ = std::fs::remove_dir_all(self.artifacts(key)?);
        match std::fs::remove_file(self.path(key)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Whether a leg queued or sent is to be stopped now, and the failed job
    /// it is stopped for (none: its matrix's `fail-fast`)
    pub fn to_stop(&self, spec: &JobSpec) -> Option<Option<String>> {
        let run = self.load(spec.run_key.as_ref()?).ok()??;
        let at = run.out.get(&spec.job)?.clone();
        if run.dropped.contains(&spec.job) {
            return Some(None);
        }
        let graph = Graph::parse(run.source.as_bytes()).ok()?;
        graph.to_cancel(&run.progress).ok()?.contains(&at).then(|| run.progress.stops(&at.0).then(|| run.failed_name.clone()).flatten())
    }

    // the runs of one workflow for one commit still going, newest first: a
    // push's and a pull request's may both be
    fn of(&self, repo: &str, commit: &str, workflow: &str) -> Vec<(String, Run)> {
        let its = |r: &Run| r.jobs.values().next().is_some_and(|s| s.repo == repo && s.commit == commit && s.workflow == workflow);
        let mut all: Vec<_> = self.all().into_iter().filter(|(_, r)| its(r)).collect();
        all.sort_by_key(|(_, r)| std::cmp::Reverse(r.since));
        all
    }

    /// The newest run of `workflow` for `commit` still going, job by job
    pub fn going(&self, repo: &str, commit: &str, workflow: &str, queue: &Queue) -> Result<Option<Going>, String> {
        let Some((_, run)) = self.of(repo, commit, workflow).into_iter().next() else { return Ok(None) };
        let graph = Graph::parse(run.source.as_bytes())?;
        let mut base = contexts(run.jobs.values().next().ok_or("a run of no job")?);
        typed_inputs(&mut base, &run.source);
        let queued: BTreeSet<String> = queue.list().into_iter().map(|s| s.job).collect();
        let mut jobs = Vec::new();
        for shape in graph.shape()? {
            let id = shape.id;
            let (state, why) = match run.progress.jobs.get(&id) {
                None | Some(JobState::Waiting) => ("waiting", None),
                Some(JobState::Skipped) => ("skipped", None),
                Some(JobState::Stopped) => ("stopped", None),
                Some(JobState::Invalid(why)) => ("invalid", Some(why.clone())),
                Some(JobState::Legs(_)) => ("legs", None),
            };
            let mut legs = Vec::new();
            if let (Some(JobState::Legs(all)), Some(spec)) = (run.progress.jobs.get(&id), run.jobs.get(&id)) {
                // a name that cannot be worked out failed its leg: the job's
                let names = graph.leg_names(&id, &run.progress, &base).unwrap_or_else(|_| vec![id.clone(); all.len()]);
                for (i, (leg, name)) in all.iter().zip(names).enumerate() {
                    let job = leg_id(spec, i);
                    let state = match leg.done {
                        Some(c) => c.word(),
                        None if !leg.started => "waiting",
                        None if queued.contains(&job) => "queued",
                        None => "running",
                    };
                    legs.push(GoingLeg { job, name, state });
                }
            }
            jobs.push(GoingJob { id, state, why, legs });
        }
        let began = run.jobs.values().map(|s| s.queued).min().unwrap_or(0);
        let by = run.jobs.values().next().map(crate::starts::By::of).unwrap_or_default();
        Ok(Some(Going { began, by, part: run.only.is_some(), source: run.source, failed: run.progress.failed.is_some(), cancelled: run.progress.cancelled, jobs }))
    }

    /// The owner stops every run of `workflow` for `commit`: what still waits
    /// here is over now and returned, what a box has is stopped by the sender
    /// (`to_stop`). A job that says it runs on a cancel still does
    pub fn cancel(&self, repo: &str, commit: &str, workflow: &str, queue: &Queue, now: u64) -> Result<Vec<JobSpec>, String> {
        let all = self.of(repo, commit, workflow);
        if all.is_empty() {
            return Err("this run is over, or another of your devices runs it".into());
        }
        let mut over = Vec::new();
        for (key, mut run) in all {
            if run.progress.cancelled {
                continue;
            }
            let graph = Graph::parse(run.source.as_bytes())?;
            run.progress.cancelled = true;
            for spec in queue.list() {
                let Some((job, leg)) = run.out.get(&spec.job).cloned() else { continue };
                queue.take(&spec.job)?;
                run.out.remove(&spec.job);
                run.groups.remove(&spec.job);
                run.never.remove(&spec.job);
                run.progress.report(&job, leg, Conclusion::Cancelled, BTreeMap::new())?;
                over.push(spec);
            }
            let mut moved = self.advance(&key, &graph, run, queue, now)?;
            self.settle(repo, &mut moved, queue, now)?;
        }
        Ok(over)
    }

    /// The runs of `repo` still going
    pub fn live(&self, repo: &str) -> Vec<Live> {
        let mut out: Vec<Live> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| self.load(e.file_name().to_str()?.strip_suffix(".json")?).ok()?)
            .filter_map(|run| {
                let spec = run.jobs.values().next()?;
                // the leg failing by a step is still on its box, and counts
                // as failed, not as still running
                let failing = usize::from(run.failing.as_ref().is_some_and(|j| run.out.contains_key(j)));
                (spec.repo == repo).then(|| {
                    Live {
                        repo: repo.into(),
                        commit: spec.commit.clone(),
                        workflow: spec.workflow.clone(),
                        failed: run.failed_name.clone(),
                        running: run.progress.running().saturating_sub(failing),
                        by: crate::starts::By::of(spec),
                    }
                })
            })
            .collect();
        out.sort_by(|a, b| (&a.commit, &a.workflow).cmp(&(&b.commit, &b.workflow)));
        out
    }

    /// The runs that failed lately, newest last
    pub fn notices(&self) -> Vec<Notice> {
        std::fs::read(self.dir.with_file_name(NOTICES)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The workflow files that could not start, newest last. A list that is
    /// damaged starts again: the next push of each branch fills it
    pub fn mistakes(&self) -> Result<Vec<Mistake>, String> {
        let kept = commonty_storage::kept::read(&self.dir.with_file_name(MISTAKES)).map_err(|e| e.to_string())?;
        Ok(kept.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    /// The workflow files at `commit` were read for an event of `reference`:
    /// `invalid` could not start, with why. What was said of the reference
    /// before goes, and a branch takes with it what no later event would. A
    /// list that cannot be kept is said here and stops no job
    pub fn looked(&self, repo: &str, reference: &str, commit: &str, invalid: &[(String, String)]) {
        let kept = self.mistakes().and_then(|before| self.keep_mistakes(&before, &Self::after(&before, repo, reference, commit, invalid)));
        if let Err(e) = kept {
            eprintln!("git: {repo}: the workflows that could not start were not kept: {e}");
        }
    }

    fn after(before: &[Mistake], repo: &str, reference: &str, commit: &str, invalid: &[(String, String)]) -> Vec<Mistake> {
        let mut all = before.to_vec();
        all.retain(|m| m.repo != repo || (m.reference != reference && (!lasts(reference) || lasts(&m.reference))));
        for (workflow, why) in invalid {
            // a pull request of a branch already said to be wrong adds nothing
            if !all.iter().any(|m| m.repo == repo && m.commit == commit && &m.workflow == workflow) {
                // the entry names the file already
                let why = why.strip_prefix(&format!("{workflow}: ")).unwrap_or(why).chars().take(MOST_WHY).collect();
                all.push(Mistake { repo: repo.into(), reference: reference.into(), commit: commit.into(), workflow: workflow.clone(), why });
            }
        }
        all.drain(..all.len().saturating_sub(MOST_MISTAKES));
        all
    }

    /// A repository deleted or renamed: nothing is said under its old name
    pub fn gone(&self, repo: &str) {
        let kept = self.mistakes().and_then(|before| {
            let all: Vec<Mistake> = before.iter().filter(|m| m.repo != repo).cloned().collect();
            self.keep_mistakes(&before, &all)
        });
        if let Err(e) = kept {
            eprintln!("git: {repo}: its run list was not tidied: {e}");
        }
    }

    fn keep_mistakes(&self, before: &[Mistake], all: &[Mistake]) -> Result<(), String> {
        if before == all {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        commonty_storage::kept::write(&self.dir.with_file_name(MISTAKES), &serde_json::to_vec(all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    /// A commit's failures are to be said again: it runs once more
    pub fn forget(&self, repo: &str, commit: &str) -> Result<(), String> {
        let mut all = self.notices();
        let before = all.len();
        all.retain(|n| !(n.repo == repo && n.commit == commit));
        if all.len() == before {
            return Ok(());
        }
        std::fs::write(self.dir.with_file_name(NOTICES), serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    fn noticed(&self, spec: &JobSpec) -> bool {
        self.notices().iter().any(|n| n.repo == spec.repo && n.commit == spec.commit && n.workflow == spec.workflow)
    }

    fn notice(&self, spec: &JobSpec, job: &str, at: u64) -> Result<(), String> {
        let mut all = self.notices();
        all.retain(|n| !(n.repo == spec.repo && n.commit == spec.commit && n.workflow == spec.workflow));
        all.push(Notice { repo: spec.repo.clone(), commit: spec.commit.clone(), workflow: spec.workflow.clone(), job: job.into(), at });
        let extra = all.len().saturating_sub(MOST_NOTICES);
        all.drain(..extra);
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.with_file_name(NOTICES), serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }
}

/// The report a job's last step left in its artifacts; a box that sent none,
/// or one that cannot be read, gave no outputs
pub fn report_of(artifacts: &[u8]) -> Report {
    let mut archive = tar::Archive::new(artifacts);
    let Ok(entries) = archive.entries() else { return Report::default() };
    for entry in entries {
        let Ok(mut entry) = entry else { break };
        let at_report = entry.path().is_ok_and(|p| {
            let parts: Vec<_> = p.components().filter(|c| *c != std::path::Component::CurDir).map(|c| c.as_os_str()).collect();
            parts == [FOLDER, FILE]
        });
        if !at_report || !entry.header().entry_type().is_file() {
            continue;
        }
        let mut bytes = Vec::new();
        if entry.by_ref().take(MOST_REPORT as u64 + 1).read_to_end(&mut bytes).is_err() {
            break;
        }
        return Report::read(&bytes).unwrap_or_default();
    }
    Report::default()
}

/// What a run shows beside its log and artifacts, as a page of Markdown: the
/// log's annotations, the job's outputs and its step summary; nothing to
/// show is no page
pub fn summary(log: &[u8], artifacts: &[u8]) -> Option<String> {
    let annotations = commonty_ci_workflow::report::annotations_of_log(&String::from_utf8_lossy(log));
    let report = report_of(artifacts);
    let mut out = String::new();
    if !annotations.is_empty() {
        out.push_str("## Annotations\n\n");
        for a in &annotations {
            let at = match (&a.file, a.line) {
                (Some(f), Some(l)) => format!(" ({f}:{l})"),
                (Some(f), None) => format!(" ({f})"),
                _ => String::new(),
            };
            let title = a.title.as_ref().map(|t| format!("{t}: ")).unwrap_or_default();
            out.push_str(&format!("- **{:?}**{at}: {title}{}\n", a.level, a.message.replace('\n', "\n  ")));
        }
        out.push('\n');
    }
    if !report.outputs.is_empty() {
        out.push_str("## Outputs\n\n");
        for (name, value) in &report.outputs {
            out.push_str(&format!("- `{name}`: {}\n", value.replace('\n', "\n  ")));
        }
        out.push('\n');
    }
    out.push_str(&report.summary);
    (!out.trim().is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::{dispatch, Dispatch};
    use commonty_ci_core::trigger::SecretMode;
    use commonty_ci_workflow::event::{Event, Repo, ZERO};
    use commonty_ci_workflow::{Settings, Who};

    const WORKFLOW: &[u8] = br#"
on: push
jobs:
  plan:
    runs-on: nixos
    outputs:
      crates: ${{ steps.list.outputs.crates }}
    steps: [{id: list, run: list}]
  test:
    needs: plan
    name: test ${{ matrix.crate }}
    runs-on: nixos
    timeout-minutes: 45
    strategy:
      max-parallel: 2
      matrix:
        crate: ${{ fromJSON(needs.plan.outputs.crates) }}
    steps: [{run: test}]
  done:
    needs: [plan, test]
    if: ${{ always() }}
    runs-on: nixos
    steps: [{run: done}]
"#;

    #[test]
    fn a_run_going_on_is_told_job_by_job_and_stopped_by_hand() {
        let tmp = tempfile::tempdir().unwrap();
        let (queue, _) = of(tmp.path(), std::str::from_utf8(WORKFLOW).unwrap());
        let runs = queue.runs();
        let sent = queue.list().remove(0);
        let commit = sent.commit.clone();
        let told = || runs.going("tool", &commit, &sent.workflow, &queue).unwrap().unwrap();
        let states = |g: &Going| g.jobs.iter().map(|j| (j.id.clone(), j.state, j.legs.iter().map(|l| (l.name.clone(), l.state)).collect::<Vec<_>>())).collect::<Vec<_>>();
        let leg = |n: &str, s: &'static str| (n.to_string(), s);
        assert_eq!(states(&told()), [("plan".into(), "legs", vec![leg("plan", "queued")]), ("test".into(), "waiting", vec![]), ("done".into(), "waiting", vec![])]);
        queue.take(&sent.job).unwrap();
        assert_eq!(told().jobs[0].legs[0].state, "running");
        runs.report(&sent, Conclusion::Success, BTreeMap::from([("crates".into(), r#"["a","b","c"]"#.into())]), &queue, 5).unwrap();
        assert_eq!(states(&told())[1].2, [leg("test a", "queued"), leg("test b", "queued"), leg("test c", "waiting")], "two at a time");
        // one leg is on a box: it is stopped by the sender, the other is over
        let mut waiting = queue.list();
        waiting.sort_by_key(|s| s.name.clone());
        queue.take(&waiting[0].job).unwrap();
        assert!(runs.cancel("tool", &commit, "other.yml", &queue, 6).is_err());
        let over = runs.cancel("tool", &commit, &sent.workflow, &queue, 6).unwrap();
        assert_eq!(over.iter().map(|s| s.name.as_deref().unwrap()).collect::<Vec<_>>(), ["test b"]);
        assert_eq!(runs.to_stop(&waiting[0]), Some(None));
        let now = told();
        assert!(now.cancelled && !now.failed);
        assert_eq!(states(&now)[1].2, [leg("test a", "running"), leg("test b", "cancelled"), leg("test c", "cancelled")]);
        // asked for twice, nothing more is over
        assert!(runs.cancel("tool", &commit, &sent.workflow, &queue, 7).unwrap().is_empty());
        runs.report(&waiting[0], Conclusion::Cancelled, BTreeMap::new(), &queue, 8).unwrap();
        assert_eq!(queue.list().iter().map(|s| s.job_name.as_str()).collect::<Vec<_>>(), ["done"], "it runs whatever came before");
    }

    // the run list says a file could not start until its branch is looked at
    // again, and nothing of another repository's
    #[test]
    fn a_mistake_is_listed_until_its_branch_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let runs = Queue::at(tmp.path()).runs();
        let bad = |w: &str| vec![(w.to_string(), "no jobs".to_string())];
        let listed = |repo: &str| cards(tmp.path(), repo).iter().map(|c| (c["commit"].as_str().unwrap().to_string(), c["workflow"].as_str().unwrap().to_string())).collect::<Vec<_>>();
        let at = |c: &str, w: &str| (c.to_string(), w.to_string());
        runs.looked("tool", "refs/heads/main", "c1", &bad("ci.yml"));
        runs.looked("tool", "refs/heads/fix", "c2", &[("ci.yml".into(), "ci.yml: no jobs".into())]);
        runs.looked("other", "refs/heads/main", "c3", &[]);
        assert_eq!(listed("tool"), [at("c2", "ci.yml"), at("c1", "ci.yml")], "newest first");
        assert_eq!(cards(tmp.path(), "tool")[0]["why"], "no jobs");
        assert!(listed("other").is_empty());
        // its pull request says no more than the branch did; a tag's own is
        // said until the next push of a branch
        runs.looked("tool", "refs/pull/1/merge", "c2", &bad("ci.yml"));
        runs.looked("tool", "refs/tags/v1", "c4", &bad("release.yml"));
        assert_eq!(listed("tool"), [at("c4", "release.yml"), at("c2", "ci.yml"), at("c1", "ci.yml")]);
        runs.looked("tool", "refs/heads/main", "c5", &[]);
        assert_eq!(listed("tool"), [at("c2", "ci.yml")]);
        runs.gone("tool");
        assert!(listed("tool").is_empty());
        // kept short, however many and however long
        for n in 0..60 {
            runs.looked("tool", &format!("refs/heads/b{n}"), &format!("d{n}"), &[("ci.yml".into(), "é".repeat(5000))]);
        }
        let kept = runs.mistakes().unwrap();
        assert_eq!(kept.len(), 50);
        assert_eq!(kept[0].why.chars().count(), 500);
    }

    fn start(dir: &Path) -> (Queue, Vec<JobSpec>) {
        let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: false };
        let event = Event::push(&repo, "refs/heads/main", ZERO, &"b".repeat(40), false, "ann", None, vec![]);
        let queue = Queue::at(dir);
        let settings = Settings::default();
        let d = Dispatch {
            repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer: true, approved: false },
            allowance_left: false, now: 10, actions: None, pull: None, once: None,
            job: None,
        };
        let (specs, invalid) = dispatch(&d, &[(".commonty/workflows/ci.yml".into(), WORKFLOW.to_vec())], &event, &queue).unwrap();
        assert!(invalid.is_empty(), "{invalid:?}");
        (queue, specs)
    }

    fn done(queue: &Queue, spec: &JobSpec, conclusion: Conclusion, outputs: &[(&str, &str)]) -> Moved {
        queue.take(&spec.job).unwrap();
        let outputs = outputs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        queue.runs().report(spec, conclusion, outputs, queue, 20).unwrap()
    }

    fn names(specs: &[JobSpec]) -> Vec<&str> {
        specs.iter().map(|s| s.name.as_deref().unwrap()).collect()
    }

    const FIVE: &str = r#"
on: push
jobs:
  a: {runs-on: nixos, steps: [{run: a}]}
  b: {runs-on: nixos, steps: [{run: b}]}
  c: {runs-on: nixos, steps: [{run: c}]}
  lint: {runs-on: nixos, continue-on-error: true, steps: [{run: l}]}
  e: {needs: c, runs-on: nixos, steps: [{run: e}]}
  report: {needs: [a, b, c, e], if: 'always()', runs-on: nixos, steps: [{run: r}]}
"#;

    fn of(dir: &Path, workflow: &str) -> (Queue, Vec<JobSpec>) {
        let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: false };
        let event_of = Event::push(&repo, "refs/heads/main", ZERO, &"b".repeat(40), false, "ann", None, vec![]);
        let queue = Queue::at(dir);
        let settings = Settings::default();
        let d = Dispatch {
            repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer: true, approved: false },
            allowance_left: false, now: 10, actions: None, pull: None, once: None,
            job: None,
        };
        let (specs, invalid) = dispatch(&d, &[(".commonty/workflows/ci.yml".into(), workflow.as_bytes().to_vec())], &event_of, &queue).unwrap();
        assert!(invalid.is_empty(), "{invalid:?}");
        (queue, specs)
    }

    fn job<'a>(specs: &'a [JobSpec], name: &str) -> &'a JobSpec {
        specs.iter().find(|s| s.job_name == name).unwrap()
    }

    fn live(queue: &Queue) -> String {
        let live = queue.runs().live("tool");
        format!("{} {}", live[0].words(), live[0].failed.clone().unwrap_or_default())
    }

    #[test]
    fn the_first_job_of_five_to_fail_fails_the_run_while_the_others_go_on() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (queue, first) = of(tmp.path(), FIVE);
        assert_eq!(live(&queue), "running ");
        let moved = done(&queue, job(&first, "a"), Conclusion::Failure, &[]);
        assert!(moved.cancel.is_empty() && moved.stopped.is_empty());
        assert_eq!(moved.because, None);
        assert_eq!(live(&queue), "failed, 3 still running a");
        assert_eq!(queue.runs().notices().len(), 1);
        // a second failure is not a second notice, and the first stays named
        done(&queue, job(&first, "b"), Conclusion::Failure, &[]);
        assert_eq!(live(&queue), "failed, 2 still running a");
        assert_eq!(queue.runs().notices()[0].job, "a");
        // the jobs that need what passed still run
        let after = done(&queue, job(&first, "c"), Conclusion::Success, &[]);
        assert_eq!(names(&after.queued), ["e"]);
    }

    #[test]
    fn a_workflow_that_stops_frees_the_rest_and_still_cleans_up() {
        let tmp = tempfile::TempDir::new().unwrap();
        let stop = format!("# commonty: on-failure=stop\n{FIVE}");
        let (queue, first) = of(tmp.path(), &stop);
        let moved = done(&queue, job(&first, "a"), Conclusion::Failure, &[]);
        assert_eq!(moved.because.as_deref(), Some("a"));
        let mut cancel = moved.cancel.clone();
        cancel.sort();
        let mut others: Vec<String> = ["b", "c", "lint"].iter().map(|n| job(&first, n).job.clone()).collect();
        others.sort();
        assert_eq!(cancel, others);
        // never started: e
        assert_eq!(moved.stopped.iter().map(|s| s.job_name.as_str()).collect::<Vec<_>>(), ["e"]);
        let mut queued = Vec::new();
        for n in ["b", "c", "lint"] {
            queued.extend(done(&queue, job(&first, n), Conclusion::Cancelled, &[]).queued);
        }
        assert_eq!(names(&queued), ["report"]);
        let end = done(&queue, &queued[0], Conclusion::Success, &[]);
        assert_eq!(end.finished, Some(Conclusion::Failure));
        assert!(queue.runs().live("tool").is_empty());
    }

    #[test]
    fn a_job_that_may_fail_does_not_count() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (queue, first) = of(tmp.path(), &format!("# commonty: on-failure=stop\n{FIVE}"));
        let moved = done(&queue, job(&first, "lint"), Conclusion::Failure, &[]);
        assert!(moved.cancel.is_empty());
        assert_eq!(live(&queue), "running ");
        assert!(queue.runs().notices().is_empty());
        let moved = done(&queue, job(&first, "b"), Conclusion::Failure, &[]);
        assert_eq!(moved.cancel.len(), 2);
        assert_eq!(live(&queue), "failed, 2 still running b");
    }

    #[test]
    fn a_failed_step_fails_the_run_before_the_job_ends() {
        let tmp = tempfile::TempDir::new().unwrap();
        let stop = format!("# commonty: on-failure=stop\n{FIVE}");
        let (queue, first) = of(tmp.path(), &stop);
        let a = job(&first, "a");
        let moved = queue.runs().failing(a, &queue, 20).unwrap();
        // the failing job itself goes on to its clean-up steps
        assert_eq!(moved.cancel.len(), 3);
        assert!(!moved.cancel.contains(&a.job));
        assert_eq!(queue.runs().to_stop(job(&first, "b")), Some(Some("a".into())));
        assert_eq!(queue.runs().to_stop(a), None);
        assert_eq!(live(&queue), "failed, 3 still running a");
        assert_eq!(queue.runs().failing(a, &queue, 20).unwrap(), Moved::default());
        // a job that may fail says nothing
        let tmp = tempfile::TempDir::new().unwrap();
        let (queue, first) = of(tmp.path(), &stop);
        queue.runs().failing(job(&first, "lint"), &queue, 20).unwrap();
        assert_eq!(live(&queue), "running ");
    }

    #[test]
    fn a_failed_matrix_leg_fails_the_run_and_fail_fast_keeps_its_meaning() {
        let workflow = |fail_fast: bool| format!("# commonty: on-failure=stop\non: push\njobs:\n  t:\n    runs-on: nixos\n    strategy: {{fail-fast: {fail_fast}, matrix: {{n: [1, 2, 3]}}}}\n    steps: [{{run: t}}]\n  other: {{runs-on: nixos, steps: [{{run: o}}]}}\n");
        for fail_fast in [true, false] {
            let tmp = tempfile::TempDir::new().unwrap();
            let (queue, first) = of(tmp.path(), &workflow(fail_fast));
            let leg = first.iter().find(|s| s.job_name == "t").unwrap();
            let moved = done(&queue, leg, Conclusion::Failure, &[]);
            // the other job stops; the matrix's own legs only with fail-fast
            assert_eq!(moved.cancel.len(), if fail_fast { 3 } else { 1 }, "{fail_fast}");
            assert_eq!(live(&queue), "failed, 3 still running t (1)", "{fail_fast}");
        }
    }

    #[test]
    fn what_already_passed_on_the_commit_does_not_run_again() {
        let tmp = tempfile::TempDir::new().unwrap();
        let four = "on: push\njobs:\n  a: {runs-on: nixos, steps: [{run: a}]}\n  b: {runs-on: nixos, steps: [{run: b}]}\n  c: {runs-on: nixos, steps: [{run: c}]}\n  e: {needs: c, runs-on: nixos, steps: [{run: e}]}\n";
        let (queue, first) = of(tmp.path(), four);
        let passed = ["a", "e", "c"].map(String::from).into();
        let moved = queue.runs().prove(job(&first, "a"), passed, &queue, 20).unwrap();
        assert!(moved.queued.is_empty());
        // e needs c, so c runs again for it
        let mut waiting: Vec<String> = queue.list().into_iter().map(|s| s.job_name).collect();
        waiting.sort();
        assert_eq!(waiting, ["b", "c"]);
        done(&queue, job(&first, "b"), Conclusion::Success, &[]);
        // e passed already: it is counted the moment it may start
        let after = done(&queue, job(&first, "c"), Conclusion::Success, &[]);
        assert!(after.queued.is_empty());
        assert_eq!(after.finished, Some(Conclusion::Success));

        // a leg of a matrix by its own check's name, and a run all proven ends
        let tmp = tempfile::TempDir::new().unwrap();
        let matrix = "on: push\njobs:\n  t:\n    runs-on: nixos\n    strategy: {matrix: {n: [1, 2]}}\n    steps: [{run: t}]\n";
        let (queue, first) = of(tmp.path(), matrix);
        queue.runs().prove(&first[0], ["t (2)".to_string()].into(), &queue, 20).unwrap();
        assert_eq!(names(&queue.list()), ["t (1)"]);
        let tmp = tempfile::TempDir::new().unwrap();
        let (queue, first) = of(tmp.path(), matrix);
        let end = queue.runs().prove(&first[0], ["t (1)", "t (2)"].map(String::from).into(), &queue, 20).unwrap();
        assert_eq!(end.finished, Some(Conclusion::Success));
        assert!(queue.list().is_empty() && queue.runs().live("tool").is_empty());
    }

    #[test]
    fn a_run_is_queued_a_leg_at_a_time_as_what_it_needs_finishes() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (queue, first) = start(tmp.path());
        assert_eq!(names(&first), ["plan"]);
        assert_eq!(queue.list(), first);
        let moved = done(&queue, &first[0], Conclusion::Success, &[("crates", r#"["a","b","c"]"#)]);
        assert_eq!(names(&moved.queued), ["test a", "test b"]);
        let a = &moved.queued[0];
        assert_eq!(a.timeout_minutes, Some(45));
        assert_eq!(a.resolved.as_ref().unwrap().matrix["crate"], "a");
        assert_eq!(a.resolved.as_ref().unwrap().needs["plan"]["result"], "success");
        assert_ne!(a.job, moved.queued[1].job);
        // the same report again moves nothing
        assert_eq!(queue.runs().report(&first[0], Conclusion::Failure, Default::default(), &queue, 20).unwrap(), Moved::default());
        let after = done(&queue, a, Conclusion::Success, &[]);
        assert_eq!(names(&after.queued), ["test c"]);
        // fail-fast: the other leg still out is to be stopped
        let failed = done(&queue, &after.queued[0], Conclusion::Failure, &[]);
        assert_eq!(failed.cancel, [moved.queued[1].job.clone()]);
        assert_eq!(failed.finished, None);
        let stopped = done(&queue, &moved.queued[1], Conclusion::Cancelled, &[]);
        assert_eq!(names(&stopped.queued), ["done"]);
        assert_eq!(stopped.queued[0].resolved.as_ref().unwrap().needs["test"]["result"], "failure");
        let end = done(&queue, &stopped.queued[0], Conclusion::Success, &[]);
        assert_eq!(end.finished, Some(Conclusion::Failure));
        assert!(std::fs::read_dir(tmp.path().join("ci/runs")).unwrap().next().is_none());
    }

    #[test]
    fn a_failed_job_leaves_the_ones_that_need_it_unqueued() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (queue, first) = start(tmp.path());
        let moved = done(&queue, &first[0], Conclusion::Failure, &[]);
        assert_eq!(names(&moved.queued), ["done"]);
        assert_eq!(moved.queued[0].resolved.as_ref().unwrap().needs["test"]["result"], "skipped");
    }

    #[test]
    fn what_a_job_uploaded_goes_to_the_jobs_after_it_until_the_run_ends() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (queue, first) = start(tmp.path());
        let mut upload = tar::Builder::new(Vec::new());
        for path in ["bundle/app.bin", ".commonty-report/report.json", "loose-file", "x/.git/config"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(3);
            header.set_mode(0o644);
            header.set_entry_type(tar::EntryType::Regular);
            upload.append_data(&mut header, path, &b"abc"[..]).unwrap();
        }
        queue.runs().keep_artifacts(&first[0], &upload.into_inner().unwrap()).unwrap();
        let moved = done(&queue, &first[0], Conclusion::Success, &[("crates", r#"["a"]"#)]);
        let next = &moved.queued[0];
        assert_eq!(next.resolved.as_ref().unwrap().artifacts.as_deref(), Some(""));
        let bare = tmp.path().join("bare.git");
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&bare).status().unwrap().success());
        let commit = queue.runs().artifacts_commit(next, &bare).unwrap().unwrap();
        let listed = std::process::Command::new("git").arg("--git-dir").arg(&bare).args(["ls-tree", "-r", "--name-only", &commit]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&listed.stdout), "bundle/app.bin\n");
        // the run over, nothing is kept
        let last = done(&queue, next, Conclusion::Success, &[]);
        let end = done(&queue, &last.queued[0], Conclusion::Success, &[]);
        assert_eq!(end.finished, Some(Conclusion::Success));
        assert_eq!(queue.runs().artifacts_commit(next, &bare).unwrap(), None);
    }

    #[test]
    fn a_run_shows_its_annotations_outputs_and_summary() {
        let log = serde_json::json!({"type": "step_finished", "output": "Standard Output:\n::error file=a.rs,line=3::broke\n"}).to_string();
        let body = serde_json::to_vec(&Report { outputs: [("v".to_string(), "1".to_string())].into(), summary: "# Built".into() }).unwrap();
        let mut tar = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        tar.append_data(&mut header, format!("{FOLDER}/{FILE}"), &body[..]).unwrap();
        let page = summary(log.as_bytes(), &tar.into_inner().unwrap()).unwrap();
        assert_eq!(page, "## Annotations\n\n- **Error** (a.rs:3): broke\n\n## Outputs\n\n- `v`: 1\n\n# Built");
        assert_eq!(summary(b"", b""), None);
    }

    #[test]
    fn a_report_is_read_from_its_own_place_in_the_artifacts_only() {
        let tar = |path: &str, body: &[u8]| {
            let mut b = tar::Builder::new(Vec::new());
            let mut h = tar::Header::new_gnu();
            h.set_size(body.len() as u64);
            h.set_mode(0o644);
            b.append_data(&mut h, path, body).unwrap();
            b.into_inner().unwrap()
        };
        let body = br#"{"outputs":{"a":"1"},"summary":""}"#;
        assert_eq!(report_of(&tar(".commonty-report/report.json", body)).outputs["a"], "1");
        assert_eq!(report_of(&tar("./.commonty-report/report.json", body)).outputs["a"], "1");
        assert!(report_of(&tar("x/.commonty-report/report.json", body)).outputs.is_empty());
        assert!(report_of(&tar(".commonty-report/report.json", b"nonsense")).outputs.is_empty());
        assert!(report_of(b"not a tar").outputs.is_empty());
    }

    // one of a group runs and one waits, newer ones taking the waiting place;
    // with cancel-in-progress the newer one takes the running place too
    #[test]
    fn a_concurrency_group_runs_one_and_keeps_the_newest_waiting() {
        let workflow = |cancel: bool| format!("on: push\nconcurrency:\n  group: ${{{{ github.workflow }}}}-${{{{ github.ref }}}}\n  cancel-in-progress: {cancel}\njobs:\n  go: {{runs-on: nixos, steps: [{{run: go}}]}}\n");
        let tmp = tempfile::tempdir().unwrap();
        let start = |dir: &Path, sha: char, cancel: bool| {
            let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: false };
            let event = Event::push(&repo, "refs/heads/main", ZERO, &sha.to_string().repeat(40), false, "ann", None, vec![]);
            let queue = Queue::at(dir);
            let settings = Settings::default();
            let d = Dispatch {
                repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer: true, approved: false },
                allowance_left: false, now: 10, actions: None, pull: None,
                once: None,
            job: None,
            };
            let (specs, invalid) = dispatch(&d, &[(".commonty/workflows/ci.yml".into(), workflow(cancel).into_bytes())], &event, &queue).unwrap();
            assert!(invalid.is_empty(), "{invalid:?}");
            (queue, specs[0].clone())
        };
        let commits = |q: &Queue| {
            let mut v: Vec<(char, bool)> = q.list().into_iter().map(|s| (s.commit.chars().next().unwrap(), q.runs().waits(&s))).collect();
            v.sort();
            v
        };

        let dir = tmp.path().join("waits");
        let (queue, first) = start(&dir, 'a', false);
        start(&dir, 'b', false);
        assert_eq!(commits(&queue), [('a', false), ('b', true)]);
        start(&dir, 'c', false);
        assert_eq!(commits(&queue), [('a', false), ('c', true)]);
        done(&queue, &first, Conclusion::Success, &[]);
        assert_eq!(commits(&queue), [('c', false)]);

        // the first is on a box: it is to be stopped, and the newer waits
        // until it has
        let dir = tmp.path().join("cancels");
        let (queue, first) = start(&dir, 'a', true);
        queue.take(&first.job).unwrap();
        assert_eq!(queue.runs().to_stop(&first), None);
        start(&dir, 'b', true);
        assert_eq!(queue.runs().to_stop(&first), Some(None));
        assert_eq!(commits(&queue), [('b', true)]);
        queue.runs().report(&first, Conclusion::Cancelled, BTreeMap::new(), &queue, 20).unwrap();
        assert_eq!(commits(&queue), [('b', false)]);
        // a queued one is dropped at once
        start(&dir, 'c', true);
        assert_eq!(commits(&queue), [('c', false)]);
    }

    // a job's own group holds only that job
    #[test]
    fn a_jobs_concurrency_group_holds_only_that_job() {
        let tmp = tempfile::tempdir().unwrap();
        let workflow = "on: push\njobs:\n  build: {runs-on: nixos, steps: [{run: b}]}\n  ship: {runs-on: nixos, concurrency: release, steps: [{run: s}]}\n";
        let (queue, one) = of(&tmp.path().join("a"), workflow);
        let waits = |q: &Queue| {
            let mut v: Vec<(String, bool)> = q.list().into_iter().map(|s| (s.job_name.clone(), q.runs().waits(&s))).collect();
            v.sort();
            v
        };
        assert_eq!(waits(&queue), [("build".into(), false), ("ship".into(), false)]);
        for spec in &one {
            queue.take(&spec.job).unwrap();
        }
        let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: false };
        let event = Event::push(&repo, "refs/heads/main", ZERO, &"c".repeat(40), false, "ann", None, vec![]);
        let settings = Settings::default();
        let d = Dispatch {
            repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer: true, approved: false },
            allowance_left: false, now: 10, actions: None, pull: None,
            once: None,
            job: None,
        };
        dispatch(&d, &[(".commonty/workflows/ci.yml".into(), workflow.as_bytes().to_vec())], &event, &queue).unwrap();
        assert_eq!(waits(&queue), [("build".into(), false), ("ship".into(), true)]);
    }

    const GROUPED: &str = "on: push\nconcurrency: one\njobs:\n  go: {runs-on: nixos, steps: [{run: go}]}\n";

    fn push(dir: &Path, name: &str, sha: char, workflow: &str) -> (Queue, Vec<JobSpec>) {
        let repo = Repo { owner: "ann".into(), name: name.into(), default_branch: "main".into(), public: false };
        let event = Event::push(&repo, "refs/heads/main", ZERO, &sha.to_string().repeat(40), false, "ann", None, vec![]);
        let queue = Queue::at(dir);
        let settings = Settings::default();
        let d = Dispatch {
            repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer: true, approved: false },
            allowance_left: false, now: 10, actions: None, pull: None,
            once: None,
            job: None,
        };
        let (specs, invalid) = dispatch(&d, &[(".commonty/workflows/ci.yml".into(), workflow.as_bytes().to_vec())], &event, &queue).unwrap();
        assert!(invalid.is_empty(), "{invalid:?}");
        (queue, specs)
    }

    // the app ending in the write of the order leaves no run refused
    #[test]
    fn an_order_cut_short_refuses_no_run() {
        for left in ["", "7x", "\u{0}\u{0}"] {
            let tmp = tempfile::tempdir().unwrap();
            let (queue, first) = push(tmp.path(), "tool", 'a', GROUPED);
            let order = tmp.path().join("ci").join("order");
            std::fs::write(&order, left).unwrap();
            let (_, second) = push(tmp.path(), "tool", 'b', GROUPED);
            assert_eq!(second.len(), 1, "{left:?}");
            // the one there was still comes first
            assert!(!queue.runs().waits(&first[0]) && queue.runs().waits(&second[0]), "{left:?}");
            assert_eq!(std::fs::read_to_string(&order).unwrap(), "2", "{left:?}");
        }
    }

    // a run's file that cannot be read holds its own jobs alone, and says so
    #[test]
    fn a_broken_run_holds_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let (queue, broken) = push(tmp.path(), "broken", 'a', GROUPED);
        let file = tmp.path().join("ci").join("runs").join(format!("{}.json", broken[0].run_key.as_ref().unwrap()));
        std::fs::write(&file, "{").unwrap();
        for (name, sha) in [("tool", 'b'), ("broken", 'c')] {
            let (_, specs) = push(tmp.path(), name, sha, GROUPED);
            assert!(!queue.runs().waits(&specs[0]), "{name}");
        }
        assert!(queue.runs().waits(&broken[0]));
        let said = |repo: &str| cards(tmp.path(), repo).iter().any(|c| c["conclusion"].as_str().unwrap().contains("cannot be read"));
        assert!(said("broken") && !said("tool"));
        // its result, if one comes, ends nothing with an error
        assert_eq!(done(&queue, &broken[0], Conclusion::Success, &[]), Moved::default());
    }

    #[test]
    fn a_job_nothing_can_run_holds_no_group() {
        let tmp = tempfile::tempdir().unwrap();
        let stuck = "on: push\nconcurrency: one\njobs:\n  go: {runs-on: no-such-machine, steps: [{run: go}]}\n";
        let (queue, held) = push(tmp.path(), "tool", 'a', stuck);
        assert!(!can_run(&held[0]));
        let (_, next) = push(tmp.path(), "tool", 'b', GROUPED);
        assert!(!queue.runs().waits(&next[0]));
        // the same for a job's own group
        let job = |on: &str| format!("on: push\njobs:\n  go: {{runs-on: {on}, concurrency: two, steps: [{{run: go}}]}}\n");
        push(tmp.path(), "tool", 'c', &job("no-such-machine"));
        let (_, next) = push(tmp.path(), "tool", 'd', &job("nixos"));
        assert!(!queue.runs().waits(&next[0]));
    }
}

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
use commonty_ci_workflow::graph::{Conclusion, Graph, Progress, Ready, Resolved};
use commonty_ci_workflow::images;
use commonty_ci_workflow::report::{Report, FILE, FOLDER, MOST_REPORT};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
}

/// What a finished job moved
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    /// jobs queued now
    pub queued: Vec<JobSpec>,
    /// queued or running jobs to stop (`fail-fast`), by job id
    pub cancel: Vec<String>,
    /// the whole run's result, once its last job is done
    pub finished: Option<Conclusion>,
}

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

/// The spec of one leg of a job that may start
fn leg_spec(run: &Run, key: &str, ready: &Ready, now: u64) -> Result<JobSpec, String> {
    let mut spec = run.jobs.get(&ready.job).cloned().ok_or("a job the run does not have")?;
    if ready.leg > 0 {
        // '#' is in no job id, so no job's name is another's leg
        spec.job = job_id(&spec.repo, &spec.commit, &spec.workflow, &format!("{}#{}", spec.job_name, ready.leg), &spec.event, spec.run_id);
    }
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
        let base = contexts(run.jobs.values().next().ok_or("a run of no job")?);
        let mut moved = Moved::default();
        for ready in graph.advance(&mut run.progress, &base)? {
            let mut spec = leg_spec(&run, key, &ready, now)?;
            // a job after others may download what they uploaded; which
            // commit holds it is the sender's to say
            if let Some(r) = spec.resolved.as_mut().filter(|r| !r.needs.is_empty()) {
                if self.artifacts(key)?.is_dir() {
                    r.artifacts = Some(String::new());
                }
            }
            queue.put(&spec)?;
            run.out.insert(spec.job.clone(), (ready.job.clone(), ready.leg));
            moved.queued.push(spec);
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
            std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
            let tmp = self.dir.join(format!(".{key}.part"));
            std::fs::write(&tmp, serde_json::to_vec(&run).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        }
        Ok(moved)
    }

    /// One workflow's jobs for one event (`specs`, as the dispatcher made
    /// them): the ones that need nothing are queued
    pub fn start(&self, source: &[u8], specs: Vec<JobSpec>, queue: &Queue, now: u64) -> Result<Moved, String> {
        let first = specs.first().ok_or("a run of no job")?;
        let key = job_id(&first.repo, &first.commit, &first.workflow, "", &first.event, first.run_id);
        let graph = Graph::parse(source)?;
        let run = Run {
            source: String::from_utf8(source.to_vec()).map_err(|_| "the workflow is not text")?,
            progress: graph.start()?,
            jobs: specs.into_iter().map(|s| (s.job_name.clone(), s)).collect(),
            out: BTreeMap::new(),
        };
        self.advance(&key, &graph, run, queue, now)
    }

    /// A queued job is done: what may start now is queued. A job of no run
    /// kept here, or one already reported, moves nothing.
    pub fn report(&self, spec: &JobSpec, conclusion: Conclusion, outputs: BTreeMap<String, String>, queue: &Queue, now: u64) -> Result<Moved, String> {
        let Some(key) = &spec.run_key else { return Ok(Moved::default()) };
        let Some(mut run) = self.load(key)? else { return Ok(Moved::default()) };
        let Some((job, leg)) = run.out.remove(&spec.job) else { return Ok(Moved::default()) };
        // outputs too large for GitHub fail the job, and nothing of them is kept
        if run.progress.report(&job, leg, conclusion, outputs).is_err() {
            run.progress.report(&job, leg, Conclusion::Failure, BTreeMap::new())?;
        }
        let graph = Graph::parse(run.source.as_bytes())?;
        self.advance(key, &graph, run, queue, now)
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

    fn start(dir: &Path) -> (Queue, Vec<JobSpec>) {
        let repo = Repo { owner: "ann".into(), name: "tool".into(), default_branch: "main".into(), public: false };
        let event = Event::push(&repo, "refs/heads/main", ZERO, &"b".repeat(40), false, "ann", None, vec![]);
        let queue = Queue::at(dir);
        let settings = Settings::default();
        let d = Dispatch {
            repo: &repo, settings: &settings, account_mode: SecretMode::Broker, who: Who { writer: true, approved: false },
            allowance_left: false, now: 10, actions: None, pull: None,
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
}

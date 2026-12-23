//! GitHub is the gate: a release is signed only for a commit on main on which
//! every required check, run for the push to main, finished and passed.
//! Pending, failed, cancelled or missing all refuse
//! (docs/design/repository-ci.md)
use super::github::Client;
use anyhow::{bail, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Where Commonty's commits are checked
pub const REPO: &str = "David-Bascom05/Commonty";

/// The floor: workflows that must have passed on the push to main whatever
/// main's protection names, by file
pub const REQUIRED: &[&str] = &[
    ".github/workflows/app.yml",
    ".github/workflows/os.yml",
    ".github/workflows/proofs.yml",
    ".github/workflows/deps.yml",
    ".github/workflows/storage.yml",
];

/// The floor workflows' gate jobs, required in main's runs whatever the
/// protection names
pub const FLOOR_CHECKS: &[&str] = &[
    "app-required",
    "os-required",
    "proofs-required",
    "cargo-deny",
    "storage-required",
];

/// The merge queue's check: main's protection requires it on pull requests'
/// heads, and it is never on main's own commits (docs/design/ci.md, How a
/// merge is allowed), so it is not asked of them
pub const QUEUE_CHECKS: &[&str] = &["queue-tested"];

/// Jobs of a floor workflow that must have run and passed in main's run, not
/// been skipped: a gate passes over a skipped job (a pull request that does
/// not touch it), and its success says nothing about the released tree then
pub const MUST_RUN: &[(&str, &[&str])] = &[(".github/workflows/storage.yml", &["tests"])];

#[derive(clap::Args)]
pub struct Checks {
    /// The full commit id to ask about
    pub rev: String,
}

pub fn run(args: &Checks) -> Result<()> {
    passed(&args.rev)?;
    println!("{}: every required check passed on GitHub", args.rev);
    Ok(())
}

/// What GitHub says about a commit, everything the gate decides from
pub struct Facts {
    /// `branches/main`'s `protection`: any token reads it, where
    /// `branches/main/protection` needs Administration, which a GitHub
    /// Actions token never has
    pub protection: Value,
    /// `git/matching-refs/tags/main`: tags whose names start with main
    pub tags: Vec<Value>,
    /// `compare/<rev>...<the commit the branches API says main is at>`
    pub compared: Value,
    /// `actions/runs?head_sha=<rev>`
    pub runs: Vec<Value>,
    /// `commits/<rev>/check-runs?filter=all`: every attempt's, never only
    /// the latest of each name
    pub check_runs: Vec<Value>,
    /// `actions/runs/<id>/attempts/<n>/jobs` for every attempt of each floor
    /// workflow's newest run, by (run id, attempt)
    pub jobs: BTreeMap<(u64, u64), Vec<Value>>,
}

/// What one attempt of a run says, from GitHub's job data: the rule the
/// merge queue shares (classify in .github/release/gate.py, tested on the same cases,
/// no_machine_cases.json). NoMachine: its only failures are jobs GitHub never
/// gave a machine (no runner name, no step started, cancelled or failed) and
/// the gate job that reports them. Failed: anything else that is not green
#[derive(Debug, PartialEq, Eq)]
pub enum Attempt {
    /// no jobs, a job not finished, or none named for the gate
    Unread,
    Clean,
    NoMachine,
    Failed,
}

pub fn classify(jobs: &[Value], gate: &str) -> Attempt {
    if jobs.is_empty()
        || jobs.iter().any(|j| j["conclusion"].is_null())
        || !jobs.iter().any(|j| j["name"].as_str() == Some(gate))
    {
        return Attempt::Unread;
    }
    let green = |j: &&Value| matches!(j["conclusion"].as_str(), Some("success" | "skipped" | "neutral"));
    let bad: Vec<&Value> = jobs.iter().filter(|j| !green(j)).collect();
    if bad.is_empty() {
        return Attempt::Clean;
    }
    let unstarted = |j: &Value| {
        j["runner_name"].as_str().is_none_or(str::is_empty)
            && !j["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|s| s["started_at"].as_str().is_some_and(|t| !t.is_empty()))
            && matches!(j["conclusion"].as_str(), Some("cancelled" | "failure"))
    };
    let lost = bad.iter().filter(|j| unstarted(j)).count();
    let rest = bad
        .iter()
        .filter(|j| !unstarted(j) && j["name"].as_str() != Some(gate))
        .count();
    if lost > 0 && rest == 0 {
        Attempt::NoMachine
    } else {
        Attempt::Failed
    }
}

fn full_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Refuses unless the commit is on main and GitHub checked exactly it, for
/// the push to main, and every required check passed
pub fn passed(rev: &str) -> Result<()> {
    if !full_id(rev) {
        bail!("{rev:?} is not a full commit id");
    }
    let github = Client::from_env()?;
    let repo = format!("repos/{REPO}");
    // the branch itself, never a name a tag could also match
    let main = github.get(&format!("{repo}/branches/main"))?;
    let head = main["commit"]["sha"].as_str().unwrap_or_default();
    if !full_id(head) {
        bail!("GitHub named no commit for the branch main. Nothing is signed");
    }
    let facts = Facts {
        protection: main["protection"].clone(),
        tags: github
            .get(&format!("{repo}/git/matching-refs/tags/main"))?
            .as_array()
            .cloned()
            .unwrap_or_default(),
        compared: github.get(&format!("{repo}/compare/{rev}...{head}?per_page=1"))?,
        runs: github.listed(
            &format!("{repo}/actions/runs?head_sha={rev}"),
            "workflow_runs",
        )?,
        check_runs: github.listed(
            &format!("{repo}/commits/{rev}/check-runs?filter=all"),
            "check_runs",
        )?,
        jobs: BTreeMap::new(),
    };
    let mut facts = facts;
    for r in newest_runs(&facts.runs, rev).values() {
        let (Some(id), attempts) = (r["id"].as_u64(), r["run_attempt"].as_u64().unwrap_or(1)) else {
            bail!("a run of {rev} without an id. Nothing is signed");
        };
        for a in 1..=attempts {
            let jobs = github.listed(&format!("{repo}/actions/runs/{id}/attempts/{a}/jobs"), "jobs")?;
            facts.jobs.insert((id, a), jobs);
        }
    }
    judge(&facts, rev)
}

pub fn judge(facts: &Facts, rev: &str) -> Result<()> {
    if facts
        .tags
        .iter()
        .any(|t| t["ref"].as_str() == Some("refs/tags/main"))
    {
        bail!("a tag named main exists: main is ambiguous. Nothing is signed");
    }
    on_main(&facts.compared, rev)?;
    let set_aside = attempts(facts, rev)?;
    let mut contexts = required_contexts(&facts.protection)?;
    contexts.retain(|c| !QUEUE_CHECKS.contains(&c.as_str()));
    contexts.extend(FLOOR_CHECKS.iter().map(|c| c.to_string()));
    let suites = verdict(&facts.runs, rev)?;
    // an earlier attempt given no machine leaves its jobs' failed checks
    // behind; they, and nothing else, are set aside
    let kept: Vec<Value> = facts
        .check_runs
        .iter()
        .filter(|c| !c["id"].as_u64().is_some_and(|i| set_aside.contains(&i)))
        .cloned()
        .collect();
    let check_runs = &kept;
    ran(check_runs, &suites, rev)?;
    let all = suites.values().copied().collect();
    checked(check_runs, &contexts, &all, rev)
}

/// The checks main's protection requires, by name. No protection, or none
/// named, refuses: the gate then has nothing of GitHub's to hold to
pub fn required_contexts(protection: &Value) -> Result<BTreeSet<String>> {
    if protection["enabled"] == Value::Bool(false) || protection["required_status_checks"]["enforcement_level"] == "off" {
        bail!("main is not protected. Nothing is signed");
    }
    let checks = &protection["required_status_checks"];
    let mut names: BTreeSet<String> = checks["contexts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str().map(String::from))
        .collect();
    names.extend(
        checks["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["context"].as_str().map(String::from)),
    );
    if names.is_empty() {
        bail!("main's branch protection requires no status check. Nothing is signed");
    }
    Ok(names)
}

/// GitHub's comparison of the commit with main's commit: main must be the
/// commit or come after it
pub fn on_main(compared: &Value, rev: &str) -> Result<()> {
    match compared["status"].as_str() {
        Some("identical" | "ahead") => Ok(()),
        other => bail!(
            "{rev} is not on main ({}). Only merged commits are released. Nothing is signed",
            other.unwrap_or("unknown")
        ),
    }
}

/// A run of this repository for the push of this commit to main. A run on
/// another branch, a fork, a pull request or a manual dispatch ran workflow
/// files someone could choose, so it does not count
fn of_main(run: &Value, rev: &str) -> bool {
    run["head_sha"].as_str() == Some(rev)
        && run["event"].as_str() == Some("push")
        && run["head_branch"].as_str() == Some("main")
        && run["head_repository"]["full_name"].as_str() == Some(REPO)
}

/// Each workflow of the floor's newest run for the push to main, by file
pub fn newest_runs<'a>(runs: &'a [Value], rev: &str) -> BTreeMap<&'static str, &'a Value> {
    REQUIRED
        .iter()
        .filter_map(|path| {
            runs.iter()
                .filter(|r| r["path"].as_str() == Some(path) && of_main(r, rev))
                .max_by_key(|r| (r["run_number"].as_u64(), r["run_attempt"].as_u64()))
                .map(|r| (*path, r))
        })
        .collect()
}

/// Every attempt of each newest run, from GitHub's job data: the newest
/// clean; an earlier one clean or given no machine (classify), never one that
/// failed on a machine it had. Job data not read refuses. Returns the ids of
/// the jobs (their check runs) of the attempts given no machine
pub fn attempts(facts: &Facts, rev: &str) -> Result<BTreeSet<u64>> {
    let mut wrong = Vec::new();
    let mut set_aside = BTreeSet::new();
    for (path, r) in newest_runs(&facts.runs, rev) {
        let name = path.trim_start_matches(".github/workflows/");
        let gate = REQUIRED
            .iter()
            .position(|p| *p == path)
            .and_then(|i| FLOOR_CHECKS.get(i))
            .copied()
            .unwrap_or_default();
        let last = r["run_attempt"].as_u64().unwrap_or(1);
        let Some(id) = r["id"].as_u64() else {
            wrong.push(format!("{name}: a run without an id"));
            continue;
        };
        for a in 1..=last {
            let Some(jobs) = facts.jobs.get(&(id, a)) else {
                wrong.push(format!("{name}: attempt {a}'s jobs not read"));
                continue;
            };
            match (classify(jobs, gate), a == last) {
                (Attempt::Unread, _) => wrong.push(format!("{name}: attempt {a}'s jobs not read")),
                (Attempt::Clean, _) => {}
                (_, true) => wrong.push(format!("{name}: attempt {a} is not green")),
                (Attempt::Failed, false) => wrong.push(format!("{name}: attempt {a} failed, and not for want of a machine")),
                (Attempt::NoMachine, false) => set_aside.extend(jobs.iter().filter_map(|j| j["id"].as_u64())),
            }
        }
    }
    if !wrong.is_empty() {
        bail!("GitHub has not passed {rev}: {}. Nothing is signed", wrong.join(", "));
    }
    Ok(set_aside)
}

/// For each workflow of the floor, its newest run for the push to main must
/// have finished with success. Returns the check suite of each newest run,
/// by workflow file
pub fn verdict(runs: &[Value], rev: &str) -> Result<BTreeMap<&'static str, u64>> {
    let mut wrong = Vec::new();
    let mut suites = BTreeMap::new();
    for path in REQUIRED {
        let newest = runs
            .iter()
            .filter(|r| r["path"].as_str() == Some(path) && of_main(r, rev))
            .max_by_key(|r| (r["run_number"].as_u64(), r["run_attempt"].as_u64()));
        let name = path.trim_start_matches(".github/workflows/");
        match newest {
            None => wrong.push(format!("{name}: no run")),
            Some(r) => {
                let status = r["status"].as_str().unwrap_or("?");
                let conclusion = r["conclusion"].as_str().unwrap_or("none");
                if status != "completed" {
                    wrong.push(format!("{name}: {status}"));
                } else if conclusion != "success" {
                    wrong.push(format!("{name}: {conclusion}"));
                }
                if let Some(s) = r["check_suite_id"].as_u64() {
                    suites.insert(*path, s);
                }
            }
        }
    }
    if !wrong.is_empty() {
        bail!(
            "GitHub has not passed {rev}: {}. Nothing is signed",
            wrong.join(", ")
        );
    }
    Ok(suites)
}

/// Each job of MUST_RUN ran in its workflow's run for main and passed: a
/// skipped one refuses, whatever the run's gate said
pub fn ran(check_runs: &[Value], suites: &BTreeMap<&'static str, u64>, rev: &str) -> Result<()> {
    let mut wrong = Vec::new();
    for (path, jobs) in MUST_RUN {
        let name = path.trim_start_matches(".github/workflows/");
        let Some(suite) = suites.get(path) else {
            wrong.push(format!("{name}: no run"));
            continue;
        };
        for job in *jobs {
            let runs: Vec<&Value> = check_runs
                .iter()
                .filter(|c| c["name"].as_str() == Some(job))
                .filter(|c| c["head_sha"].as_str() == Some(rev))
                .filter(|c| c["check_suite"]["id"].as_u64() == Some(*suite))
                .collect();
            if runs.is_empty() {
                wrong.push(format!("{name} {job}: no run"));
            }
            for c in runs {
                if c["status"].as_str() != Some("completed") || c["conclusion"].as_str() != Some("success") {
                    wrong.push(format!("{name} {job}: {}", c["conclusion"].as_str().unwrap_or("not finished")));
                }
            }
        }
    }
    if !wrong.is_empty() {
        bail!("GitHub has not tested {rev} whole: {}. Nothing is signed", wrong.join(", "));
    }
    Ok(())
}

/// Each check main's protection names must have run in those suites, and
/// passed every time it did
pub fn checked(
    check_runs: &[Value],
    contexts: &BTreeSet<String>,
    suites: &BTreeSet<u64>,
    rev: &str,
) -> Result<()> {
    let mut wrong = Vec::new();
    for name in contexts {
        let ran: Vec<&Value> = check_runs
            .iter()
            .filter(|c| c["name"].as_str() == Some(name))
            .filter(|c| c["head_sha"].as_str() == Some(rev))
            .filter(|c| {
                c["check_suite"]["id"]
                    .as_u64()
                    .is_some_and(|s| suites.contains(&s))
            })
            .collect();
        if ran.is_empty() {
            wrong.push(format!("{name}: no run"));
        }
        for c in ran {
            if c["status"].as_str() != Some("completed") {
                wrong.push(format!("{name}: {}", c["status"].as_str().unwrap_or("?")));
            } else if c["conclusion"].as_str() != Some("success") {
                wrong.push(format!(
                    "{name}: {}",
                    c["conclusion"].as_str().unwrap_or("none")
                ));
            }
        }
    }
    if !wrong.is_empty() {
        bail!(
            "GitHub has not passed {rev}: {}. Nothing is signed",
            wrong.join(", ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const REV: &str = "cccccccccccccccccccccccccccccccccccccccc";

    fn run(path: &str, number: u64, status: &str, conclusion: Option<&str>) -> Value {
        json!({ "id": number, "path": path, "head_sha": REV, "event": "push", "head_branch": "main",
                "head_repository": { "full_name": REPO }, "check_suite_id": number * 10,
                "run_number": number, "run_attempt": 1, "status": status, "conclusion": conclusion })
    }

    fn green() -> Vec<Value> {
        REQUIRED
            .iter()
            .enumerate()
            .map(|(i, p)| run(p, i as u64 + 1, "completed", Some("success")))
            .collect()
    }

    fn check(suite: u64, status: &str, conclusion: Option<&str>) -> Value {
        json!({ "name": "required", "head_sha": REV, "check_suite": { "id": suite },
                "status": status, "conclusion": conclusion })
    }

    fn facts() -> Facts {
        Facts {
            protection: json!({ "required_status_checks": {
                "contexts": ["required"], "checks": [{ "context": "required", "app_id": 15368 }] } }),
            tags: vec![json!({ "ref": "refs/tags/main-old" })],
            compared: json!({ "status": "ahead" }),
            runs: green(),
            check_runs: (1..=5)
                .map(|i| check(i * 10, "completed", Some("success")))
                .chain(FLOOR_CHECKS.iter().zip(1..).map(|(n, i)| job(n, i * 10, "completed", Some("success"))))
                .chain([job("tests", 50, "completed", Some("success"))])
                .collect(),
            // each run's one attempt, as GitHub's job data has it
            jobs: FLOOR_CHECKS
                .iter()
                .zip(1..)
                .map(|(n, i)| ((i, 1), vec![attempt_job(n, "success", true, i * 1000 + 1)]))
                .collect(),
        }
    }

    fn job(name: &str, suite: u64, status: &str, conclusion: Option<&str>) -> Value {
        json!({ "name": name, "head_sha": REV, "check_suite": { "id": suite },
                "status": status, "conclusion": conclusion })
    }

    fn attempt_job(name: &str, conclusion: &str, machine: bool, id: u64) -> Value {
        json!({ "id": id, "name": name, "conclusion": conclusion,
                "runner_name": if machine { "GitHub Actions 1" } else { "" },
                "steps": if machine { json!([{ "started_at": "2026-12-22T00:00:00Z" }]) } else { json!([]) } })
    }

    /// app.yml's run (id 1) with one attempt for each of `said`, the last
    /// the newest: green, no machine, failed, cut short (a job with a machine
    /// cancelled) or red (the newest failed)
    fn attempts_of(said: &[&str]) -> Facts {
        let mut f = facts();
        f.runs[0]["run_attempt"] = json!(said.len());
        f.check_runs.retain(|c| c["name"] != "app-required");
        for (a, how) in (1..).zip(said) {
            let gate_id = 10_000 + a;
            let ok = *how == "green";
            let mut jobs = match *how {
                "green" => vec![attempt_job("linux", "success", true, 0)],
                "no machine" => vec![attempt_job("platforms (macos-latest)", "cancelled", false, 0)],
                "cut short" => vec![attempt_job("platforms (macos-latest)", "cancelled", true, 0)],
                _ => vec![attempt_job("linux", "failure", true, 0)],
            };
            jobs.push(attempt_job("app-required", if ok { "success" } else { "failure" }, true, gate_id));
            f.jobs.insert((1, a), jobs);
            let mut c = job("app-required", 10, "completed", Some(if ok { "success" } else { "failure" }));
            c["id"] = json!(gate_id);
            f.check_runs.push(c);
        }
        if *said.last().unwrap() != "green" {
            f.runs[0]["conclusion"] = json!("failure");
        }
        f
    }

    #[test]
    fn attempts_given_no_machine_then_green_pass() {
        judge(&attempts_of(&["no machine", "no machine", "green"]), REV).unwrap();
    }

    #[test]
    fn a_real_failure_then_green_refuses() {
        let e = judge(&attempts_of(&["failed", "green"]), REV).unwrap_err().to_string();
        assert!(e.contains("attempt 1 failed, and not for want of a machine"), "{e}");
    }

    #[test]
    fn a_job_with_a_machine_cancelled_then_green_refuses() {
        assert!(judge(&attempts_of(&["cut short", "green"]), REV).is_err());
        assert!(judge(&attempts_of(&["no machine", "cut short", "green"]), REV).is_err());
    }

    #[test]
    fn a_missing_attempt_refuses() {
        let mut f = attempts_of(&["no machine", "green"]);
        f.jobs.remove(&(1, 1));
        let e = judge(&f, REV).unwrap_err().to_string();
        assert!(e.contains("attempt 1's jobs not read"), "{e}");
    }

    #[test]
    fn an_attempt_with_no_jobs_or_one_unfinished_refuses() {
        let mut f = attempts_of(&["no machine", "green"]);
        f.jobs.insert((1, 1), vec![]);
        assert!(judge(&f, REV).unwrap_err().to_string().contains("attempt 1's jobs not read"));
        let mut f = attempts_of(&["no machine", "green"]);
        f.jobs.get_mut(&(1, 1)).unwrap()[0]["conclusion"] = Value::Null;
        assert!(judge(&f, REV).unwrap_err().to_string().contains("attempt 1's jobs not read"));
        let mut f = facts();
        f.jobs.insert((1, 1), vec![attempt_job("linux", "success", true, 1)]);
        assert!(judge(&f, REV).unwrap_err().to_string().contains("attempt 1's jobs not read"));
    }

    #[test]
    fn green_then_red_refuses() {
        assert!(judge(&attempts_of(&["green", "red"]), REV).is_err());
    }

    #[test]
    fn an_old_check_counts_unless_its_attempt_had_no_machine() {
        let mut f = attempts_of(&["no machine", "green"]);
        let mut c = job("app-required", 10, "completed", Some("failure"));
        c["id"] = json!(999_999);
        f.check_runs.push(c);
        assert!(judge(&f, REV).is_err());
    }

    #[test]
    fn the_rule_is_the_queues() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("no_machine_cases.json")).unwrap();
        assert!(cases.len() >= 9);
        for c in &cases {
            let jobs: Vec<Value> = c["jobs"].as_array().unwrap().clone();
            let want = match c["want"].as_str().unwrap() {
                "unread" => Attempt::Unread,
                "clean" => Attempt::Clean,
                "no machine" => Attempt::NoMachine,
                _ => Attempt::Failed,
            };
            assert_eq!(classify(&jobs, c["gate"].as_str().unwrap()), want, "{}", c["case"]);
        }
    }

    #[test]
    fn a_gate_passing_over_skipped_storage_tests_is_not_enough() {
        // storage.yml's run passed and its gate too, but its tests were
        // skipped: this tree was never tested
        let mut f = facts();
        let at = f.check_runs.len() - 1;
        f.check_runs[at] = job("tests", 50, "completed", Some("skipped"));
        let e = judge(&f, REV).unwrap_err().to_string();
        assert!(e.contains("storage.yml tests: skipped"), "{e}");
        // never run at all
        let mut f = facts();
        f.check_runs.pop();
        assert!(judge(&f, REV).is_err());
        // a passing run of the tests elsewhere (a pull request's suite)
        let mut f = facts();
        let at = f.check_runs.len() - 1;
        f.check_runs[at] = job("tests", 77, "completed", Some("success"));
        assert!(judge(&f, REV).is_err());
    }

    #[test]
    fn every_required_check_passed_on_main() {
        judge(&facts(), REV).unwrap();
        let mut f = facts();
        f.compared = json!({ "status": "identical" });
        judge(&f, REV).unwrap();
    }

    #[test]
    fn pending_failed_cancelled_or_missing_workflows_refuse() {
        for (status, conclusion) in [
            ("in_progress", None),
            ("queued", None),
            ("completed", Some("failure")),
            ("completed", Some("cancelled")),
            ("completed", Some("skipped")),
            ("completed", Some("timed_out")),
        ] {
            let mut f = facts();
            f.runs[1] = run(REQUIRED[1], 2, status, conclusion);
            assert!(judge(&f, REV).is_err(), "{status} {conclusion:?}");
        }
        let mut f = facts();
        f.runs.remove(3);
        assert!(judge(&f, REV).is_err());
        f.runs.clear();
        assert!(judge(&f, REV).is_err());
    }

    #[test]
    fn only_this_commit_counts() {
        assert!(judge(&facts(), &"d".repeat(40)).is_err());
        let mut f = facts();
        f.runs[0]["head_sha"] = json!("d".repeat(40));
        assert!(judge(&f, REV).is_err());
    }

    #[test]
    fn only_this_repositorys_push_to_main_counts() {
        for event in ["pull_request", "pull_request_target", "workflow_dispatch"] {
            let mut f = facts();
            f.runs[2]["event"] = json!(event);
            assert!(judge(&f, REV).is_err(), "{event}");
        }
        let mut f = facts();
        f.runs[2]["head_branch"] = json!("storage-retention");
        assert!(judge(&f, REV).is_err());
        let mut f = facts();
        f.runs[2]["head_repository"]["full_name"] = json!("someone/Commonty");
        assert!(judge(&f, REV).is_err());
        let mut f = facts();
        f.runs[2]["head_repository"] = Value::Null;
        assert!(judge(&f, REV).is_err());
    }

    #[test]
    fn the_newest_run_decides() {
        let mut f = facts();
        f.runs
            .push(run(REQUIRED[0], 9, "completed", Some("failure")));
        assert!(judge(&f, REV).is_err());
        let mut f = facts();
        f.runs.push(run(REQUIRED[0], 9, "in_progress", None));
        assert!(judge(&f, REV).is_err());
        let mut f = facts();
        f.runs[0] = run(REQUIRED[0], 1, "completed", Some("failure"));
        f.runs
            .push(run(REQUIRED[0], 9, "completed", Some("success")));
        f.check_runs.push(check(90, "completed", Some("success")));
        f.check_runs.push(job("app-required", 90, "completed", Some("success")));
        f.jobs.insert((9, 1), vec![attempt_job("app-required", "success", true, 9001)]);
        judge(&f, REV).unwrap();
    }

    #[test]
    fn only_a_commit_on_main_is_released() {
        for status in ["behind", "diverged"] {
            let mut f = facts();
            f.compared = json!({ "status": status });
            assert!(judge(&f, REV).is_err(), "{status}");
        }
        let mut f = facts();
        f.compared = json!({ "message": "Not Found" });
        assert!(judge(&f, REV).is_err());
    }

    #[test]
    fn a_tag_named_main_refuses() {
        let mut f = facts();
        f.tags.push(json!({ "ref": "refs/tags/main" }));
        assert!(judge(&f, REV).is_err());
    }

    // what `branches/main` says, protected and not (GitHub, 2026-12-20)
    #[test]
    fn mains_protection_is_read_from_the_branch() {
        let protected = json!({ "enabled": true, "required_status_checks": {
            "enforcement_level": "non_admins", "contexts": ["os-required"],
            "checks": [{ "context": "os-required", "app_id": 15368 }, { "context": "vm-required", "app_id": 15368 }] } });
        assert_eq!(
            required_contexts(&protected).unwrap(),
            BTreeSet::from(["os-required".to_string(), "vm-required".to_string()])
        );
        let open = json!({ "enabled": false, "required_status_checks": {
            "enforcement_level": "off", "contexts": [], "checks": [] } });
        assert!(required_contexts(&open).is_err());
        let off = json!({ "enabled": true, "required_status_checks": {
            "enforcement_level": "off", "contexts": ["os-required"], "checks": [] } });
        assert!(required_contexts(&off).is_err());
    }

    #[test]
    fn mains_protection_must_name_checks() {
        let mut f = facts();
        f.protection = json!({ "message": "Branch not protected" });
        assert!(judge(&f, REV).is_err());
        let mut f = facts();
        f.protection = json!({ "required_status_checks": { "contexts": [], "checks": [] } });
        assert!(judge(&f, REV).is_err());
        let mut f = facts();
        f.protection =
            json!({ "required_status_checks": { "checks": [{ "context": "required" }] } });
        judge(&f, REV).unwrap();
    }

    #[test]
    fn with_only_the_queues_check_required_the_gate_jobs_decide() {
        let mut f = facts();
        f.protection = json!({ "required_status_checks": {
            "contexts": ["queue-tested"], "checks": [{ "context": "queue-tested", "app_id": 15368 }] } });
        judge(&f, REV).unwrap();
        for gone in FLOOR_CHECKS {
            let mut g = facts();
            g.protection = f.protection.clone();
            g.check_runs.retain(|c| c["name"].as_str() != Some(gone));
            let e = judge(&g, REV).unwrap_err().to_string();
            assert!(e.contains(&format!("{gone}: no run")), "{e}");
        }
        let mut g = facts();
        g.protection = f.protection.clone();
        let at = g.check_runs.iter().position(|c| c["name"] == "storage-required").unwrap();
        g.check_runs[at] = job("storage-required", 50, "completed", Some("failure"));
        assert!(judge(&g, REV).is_err());
    }

    #[test]
    fn every_check_the_protection_names_must_pass_in_mains_runs() {
        let mut f = facts();
        f.protection["required_status_checks"]["contexts"] = json!(["required", "lint"]);
        assert!(judge(&f, REV).is_err(), "lint never ran");
        let mut f = facts();
        f.check_runs[2] = check(30, "completed", Some("failure"));
        assert!(judge(&f, REV).is_err());
        let mut f = facts();
        f.check_runs[2] = check(30, "in_progress", None);
        assert!(judge(&f, REV).is_err());
        // a passing run of the check in another suite (a branch, a pull
        // request) does not stand in for main's
        let mut f = facts();
        f.check_runs = vec![check(77, "completed", Some("success"))];
        assert!(judge(&f, REV).is_err());
    }
}

//! GitHub is the gate: a release is signed only for a commit on main on which
//! every required workflow, run for the push to main, finished and passed.
//! Pending, failed, cancelled or missing all refuse
//! (docs/design/repository-ci.md)
use super::github::Client;
use anyhow::{bail, Result};
use serde_json::Value;

/// Where Commonty's commits are checked
pub const REPO: &str = "David-Bascom05/Commonty";

/// The workflows that run on every push to main, by file
pub const REQUIRED: &[&str] = &[
    ".github/workflows/app.yml",
    ".github/workflows/os.yml",
    ".github/workflows/proofs.yml",
    ".github/workflows/storage.yml",
];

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

/// Refuses unless the commit is on main and GitHub checked exactly it, for
/// the push to main, and every required workflow passed
pub fn passed(rev: &str) -> Result<()> {
    if !matches!(rev.len(), 40 | 64) || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("{rev:?} is not a full commit id");
    }
    let github = Client::from_env()?;
    on_main(&github.compare(REPO, rev, "main")?, rev)?;
    verdict(&github.runs(REPO, rev)?, rev)
}

/// GitHub's comparison of the commit with main: main must be the commit or
/// come after it
pub fn on_main(compared: &Value, rev: &str) -> Result<()> {
    match compared["status"].as_str() {
        Some("identical" | "ahead") => Ok(()),
        other => bail!(
            "{rev} is not on main ({}). Only merged commits are released. Nothing is signed",
            other.unwrap_or("unknown")
        ),
    }
}

/// For each required workflow, its newest run for the push of this commit to
/// main must have finished with success. A run on another branch, a pull
/// request or a manual dispatch ran workflow files the commit's author could
/// choose, so it does not count
pub fn verdict(runs: &[Value], rev: &str) -> Result<()> {
    let mut wrong = Vec::new();
    for path in REQUIRED {
        let newest = runs
            .iter()
            .filter(|r| r["path"].as_str() == Some(path))
            .filter(|r| r["head_sha"].as_str() == Some(rev))
            .filter(|r| r["event"].as_str() == Some("push"))
            .filter(|r| r["head_branch"].as_str() == Some("main"))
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
        json!({ "path": path, "head_sha": REV, "event": "push", "head_branch": "main", "run_number": number,
                "run_attempt": 1, "status": status, "conclusion": conclusion })
    }

    fn green() -> Vec<Value> {
        REQUIRED
            .iter()
            .map(|p| run(p, 1, "completed", Some("success")))
            .collect()
    }

    #[test]
    fn every_required_workflow_passed() {
        verdict(&green(), REV).unwrap();
    }

    #[test]
    fn pending_failed_cancelled_or_missing_refuse() {
        for (status, conclusion) in [
            ("in_progress", None),
            ("queued", None),
            ("completed", Some("failure")),
            ("completed", Some("cancelled")),
            ("completed", Some("skipped")),
            ("completed", Some("timed_out")),
        ] {
            let mut runs = green();
            runs[1] = run(REQUIRED[1], 1, status, conclusion);
            assert!(verdict(&runs, REV).is_err(), "{status} {conclusion:?}");
        }
        let mut runs = green();
        runs.remove(3);
        assert!(verdict(&runs, REV).is_err());
        assert!(verdict(&[], REV).is_err());
    }

    #[test]
    fn only_this_commit_counts() {
        let other = "d".repeat(40);
        assert!(verdict(&green(), &other).is_err());
        let mut runs = green();
        runs[0]["head_sha"] = json!(other);
        assert!(verdict(&runs, REV).is_err());
    }

    #[test]
    fn only_a_push_to_main_counts() {
        for event in ["pull_request", "pull_request_target", "workflow_dispatch"] {
            let mut runs = green();
            runs[2]["event"] = json!(event);
            assert!(verdict(&runs, REV).is_err(), "{event}");
        }
        let mut runs = green();
        runs[2]["head_branch"] = json!("storage-retention");
        assert!(verdict(&runs, REV).is_err());
    }

    #[test]
    fn only_a_commit_on_main_is_released() {
        on_main(&json!({ "status": "identical" }), REV).unwrap();
        on_main(&json!({ "status": "ahead" }), REV).unwrap();
        for status in ["behind", "diverged"] {
            assert!(
                on_main(&json!({ "status": status }), REV).is_err(),
                "{status}"
            );
        }
        assert!(on_main(&json!({ "message": "Not Found" }), REV).is_err());
    }

    #[test]
    fn the_newest_run_decides() {
        let mut runs = green();
        runs.push(run(REQUIRED[0], 2, "completed", Some("failure")));
        assert!(verdict(&runs, REV).is_err());
        let mut runs = green();
        runs.push(run(REQUIRED[0], 2, "in_progress", None));
        assert!(verdict(&runs, REV).is_err());
        let mut runs = green();
        runs[0] = run(REQUIRED[0], 1, "completed", Some("failure"));
        runs.push(run(REQUIRED[0], 2, "completed", Some("success")));
        verdict(&runs, REV).unwrap();
    }
}

//! GitHub is the gate: a release is signed only for a commit on main whose
//! newest complete run of each of the six workflows passed. A complete run is
//! one started by hand on main at that commit without a base: it asks for
//! every test, and leaves out only what already passed on the same inputs
//! (docs/design/repository-ci.md, The gate). .github/release/gate.py is the same rule
use super::github::Client;
use anyhow::{bail, Result};
use serde_json::Value;

/// Where Commonty's commits are checked
pub const REPO: &str = "David-Bascom05/Commonty";

/// The workflows, by file and by name; the same as gate.py's WORKFLOWS
pub const REQUIRED: &[&str] = &["app", "os", "proofs", "deps", "storage", "vm"];

#[derive(clap::Args)]
pub struct Checks {
    /// The full commit id to ask about
    pub rev: String,
}

pub fn run(args: &Checks) -> Result<()> {
    passed(&args.rev)?;
    println!("{}: every workflow's complete run passed on GitHub", args.rev);
    Ok(())
}

/// What GitHub says about a commit, everything the gate decides from
pub struct Facts {
    /// `branches/main`'s `protection`, which any token reads
    pub protection: Value,
    /// `git/matching-refs/tags/main`: tags whose names start with main
    pub tags: Vec<Value>,
    /// `compare/<rev>...<the commit the branches API says main is at>`
    pub compared: Value,
    /// `actions/runs?head_sha=<rev>&event=workflow_dispatch`
    pub runs: Vec<Value>,
}

fn full_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Refuses unless the commit is on main and passed whole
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
    let tags = github.get(&format!("{repo}/git/matching-refs/tags/main"))?;
    let facts = Facts {
        protection: main["protection"].clone(),
        tags: tags.as_array().cloned().unwrap_or_default(),
        compared: github.get(&format!("{repo}/compare/{rev}...{head}?per_page=1"))?,
        runs: github.listed(&format!("{repo}/actions/runs?head_sha={rev}&event=workflow_dispatch"), "workflow_runs")?,
    };
    judge(&facts, rev)
}

pub fn judge(facts: &Facts, rev: &str) -> Result<()> {
    if facts.tags.iter().any(|t| t["ref"].as_str() == Some("refs/tags/main")) {
        bail!("a tag named main exists: main is ambiguous. Nothing is signed");
    }
    // main is the commit or comes after it
    match facts.compared["status"].as_str() {
        Some("identical" | "ahead") => {}
        other => bail!(
            "{rev} is not on main ({}). Only merged commits are released. Nothing is signed",
            other.unwrap_or("unknown")
        ),
    }
    let checks = &facts.protection["required_status_checks"];
    let named = |k: &str| checks[k].as_array().is_some_and(|c| !c.is_empty());
    if facts.protection["enabled"] == Value::Bool(false)
        || checks["enforcement_level"] == "off"
        || !(named("contexts") || named("checks"))
    {
        bail!("main is not protected by a required check. Nothing is signed");
    }
    let wrong: Vec<String> = REQUIRED
        .iter()
        .filter_map(|name| {
            let newest = facts
                .runs
                .iter()
                .filter(|r| complete(r, name, rev))
                .max_by_key(|r| r["run_number"].as_u64());
            let said = match newest {
                None => "no complete run",
                Some(r) if r["status"].as_str() != Some("completed") => r["status"].as_str().unwrap_or("?"),
                Some(r) => r["conclusion"].as_str().unwrap_or("none"),
            };
            (said != "success").then(|| format!("{name}: {said}"))
        })
        .collect();
    if !wrong.is_empty() {
        bail!(
            "GitHub has not passed {rev}: {}. Start what is missing with .github/release/gate.py start. Nothing is signed",
            wrong.join(", ")
        );
    }
    Ok(())
}

/// A complete run of a workflow at rev: started by hand on main without a
/// base, which its title would name, in this repository. Never a push's, a
/// pull request's, a fork's or the merge queue's
fn complete(run: &Value, name: &str, rev: &str) -> bool {
    run["path"].as_str() == Some(format!(".github/workflows/{name}.yml").as_str())
        && run["head_sha"].as_str() == Some(rev)
        && run["event"].as_str() == Some("workflow_dispatch")
        && run["head_branch"].as_str() == Some("main")
        && run["display_title"].as_str() == Some(name)
        && run["head_repository"]["full_name"].as_str() == Some(REPO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const REV: &str = "cccccccccccccccccccccccccccccccccccccccc";

    fn run(name: &str, number: u64, status: &str, conclusion: Option<&str>) -> Value {
        json!({ "id": number, "run_number": number, "path": format!(".github/workflows/{name}.yml"),
                "head_sha": REV, "event": "workflow_dispatch", "head_branch": "main", "display_title": name,
                "head_repository": { "full_name": REPO }, "status": status, "conclusion": conclusion })
    }

    fn facts() -> Facts {
        Facts {
            protection: json!({ "enabled": true, "required_status_checks": { "contexts": ["queue-tested"] } }),
            tags: vec![json!({ "ref": "refs/tags/main-old" })],
            compared: json!({ "status": "ahead" }),
            runs: (1..).zip(REQUIRED).map(|(i, n)| run(n, i, "completed", Some("success"))).collect(),
        }
    }

    fn why(f: &Facts) -> String {
        judge(f, REV).unwrap_err().to_string()
    }

    #[test]
    fn six_complete_runs_that_passed_are_enough() {
        judge(&facts(), REV).unwrap();
    }

    #[test]
    fn a_workflow_missing_pending_or_not_passed_refuses() {
        for (i, name) in REQUIRED.iter().enumerate() {
            let mut f = facts();
            f.runs.remove(i);
            assert!(why(&f).contains(&format!("{name}: no complete run")));
        }
        for (status, conclusion) in [
            ("queued", None),
            ("in_progress", None),
            ("completed", Some("failure")),
            ("completed", Some("cancelled")),
            ("completed", Some("skipped")),
            ("completed", Some("timed_out")),
            ("completed", None),
        ] {
            let mut f = facts();
            f.runs[5] = run("vm", 6, status, conclusion);
            assert!(why(&f).ends_with("Nothing is signed"), "{status} {conclusion:?}");
        }
    }

    #[test]
    fn the_newest_run_decides() {
        let mut f = facts();
        f.runs.insert(0, run("app", 90, "completed", Some("failure")));
        assert!(why(&f).contains("app: failure"));
        f.runs.insert(0, run("app", 91, "completed", Some("success")));
        judge(&f, REV).unwrap();
    }

    #[test]
    fn only_a_complete_run_of_this_commit_on_main_counts() {
        for (key, value) in [
            ("head_sha", json!("d".repeat(40))),
            ("event", json!("push")),
            ("event", json!("pull_request")),
            ("head_branch", json!("queue/7")),
            ("head_branch", json!("app-v0.14")),
            ("display_title", json!(format!("app queue/base {}", "a".repeat(40)))),
            ("display_title", json!("app by hand storage-mixed")),
            ("display_title", json!("app by hand only windows")),
            ("head_repository", json!({ "full_name": "someone/Commonty" })),
            ("path", json!(".github/workflows/other.yml")),
        ] {
            let mut f = facts();
            f.runs[0][key] = value.clone();
            assert!(why(&f).contains("app: no complete run"), "{key} {value}");
        }
    }

    #[test]
    fn only_a_commit_on_a_protected_main() {
        for status in [json!("behind"), json!("diverged"), Value::Null] {
            let mut f = facts();
            f.compared = json!({ "status": status });
            assert!(why(&f).contains("is not on main"));
        }
        let mut f = facts();
        f.tags.push(json!({ "ref": "refs/tags/main" }));
        assert!(why(&f).contains("ambiguous"));
        for protection in [
            Value::Null,
            json!({ "enabled": false, "required_status_checks": { "contexts": ["queue-tested"] } }),
            json!({ "enabled": true, "required_status_checks": { "contexts": [], "checks": [] } }),
            json!({ "enabled": true, "required_status_checks": { "enforcement_level": "off", "contexts": ["x"] } }),
        ] {
            let mut f = facts();
            f.protection = protection;
            assert!(why(&f).contains("not protected"));
        }
    }

    #[test]
    fn a_commit_id_is_whole() {
        assert!(passed("main").is_err());
        assert!(passed("abc123").is_err());
    }
}

//! Workflow discovery and triggers (docs/design/ci.md, Workflows, Triggers,
//! Who may trigger): which workflows a repository has, which of their jobs
//! an event runs, with what `github` context, and whether each runs now, on
//! which hardware and with what secrets (`commonty_ci_core::trigger`).

pub mod actions;
pub mod cache;
pub mod checks;
pub mod context;
pub mod cron;
pub mod event;
pub mod expr;
pub mod glob;
pub mod graph;
pub mod images;
pub mod library;
pub mod release;
pub mod report;
pub mod resolve;
pub mod secrets;
pub mod warrant;
pub mod workflow;

use commonty_ci_core::trigger::{decide, Request, SecretMode, TriggerDecision};
use commonty_ci_core::Visibility;
use context::{Context, Run};
use event::{Event, Repo};
use sha2::{Digest, Sha256};
use workflow::Workflow;

pub const DEFAULT_FOLDER: &str = ".commonty";

/// A repository's CI settings (its Settings tab), beside the account's Git
/// settings. None takes the account's.
#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    /// workflows are read from `<folder>/workflows/`
    pub folder: String,
    pub secret_mode: Option<SecretMode>,
    pub own_devices_only: bool,
    /// what a failed job does to the rest, unless the workflow says
    pub on_failure: Option<graph::OnFailure>,
    /// a private repository's jobs get the address of GitHub's API
    pub github_api: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { folder: DEFAULT_FOLDER.into(), secret_mode: None, own_devices_only: false, on_failure: None, github_api: false }
    }
}

/// A folder name: one to three plain path parts (`.commonty`, `.github`,
/// `ci/flows`), no `..`.
pub fn folder_ok(folder: &str) -> bool {
    let parts: Vec<&str> = folder.split('/').collect();
    !folder.is_empty()
        && folder.len() <= 100
        && parts.len() <= 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && *p != "."
                && *p != ".."
                && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
}

/// The workflow files among a commit's paths: `<folder>/workflows/*.yml` and
/// `*.yaml`, not in sub-folders (as GitHub).
pub fn workflow_paths(folder: &str, paths: &[String]) -> Vec<String> {
    let prefix = format!("{folder}/workflows/");
    let mut out: Vec<String> = paths
        .iter()
        .filter(|p| {
            p.strip_prefix(&prefix)
                .is_some_and(|name| !name.contains('/') && (name.ends_with(".yml") || name.ends_with(".yaml")) && name.len() > 4)
        })
        .cloned()
        .collect();
    out.sort();
    out
}

pub fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Who caused the event, as the trigger rules need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Who {
    /// has Write on the repository
    pub writer: bool,
    /// someone with Write approved this pull request revision to run
    pub approved: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Planned {
    pub workflow: String,
    pub workflow_digest: String,
    pub workflow_name: String,
    pub job: String,
    pub needs: Vec<String>,
    pub runs_on: Vec<String>,
    pub environment: Option<String>,
    pub reusable: Option<String>,
    pub oidc: bool,
    pub audiences: Vec<String>,
    pub decision: TriggerDecision,
    pub context: Context,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Plan {
    pub jobs: Vec<Planned>,
    /// workflows that could not be read, with why: shown on the run list
    pub invalid: Vec<(String, String)>,
}

pub struct Facts<'a> {
    pub repo: &'a Repo,
    pub settings: &'a Settings,
    /// the account's Git settings' mode (Broker unless changed)
    pub account_mode: SecretMode,
    pub who: Who,
    pub allowance_left: bool,
    /// the first run id and run number to give (one each per workflow)
    pub run_id: u64,
    pub run_number: u64,
}

/// The jobs `event` runs. `files` are the workflow files at `event.sha`
/// (workflow_paths, read from that commit): a push and a pull request read
/// their own commit's workflows, everything else the default branch's, as
/// on GitHub.
pub fn plan(facts: &Facts, files: &[(String, Vec<u8>)], event: &Event) -> Plan {
    let mut jobs = Vec::new();
    let mut invalid = Vec::new();
    for (i, (path, bytes)) in files.iter().enumerate() {
        let w: Workflow = match workflow::parse(path, bytes) {
            Ok(w) => w,
            Err(e) => {
                invalid.push((path.clone(), e));
                continue;
            }
        };
        match event::fires(&w, event) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                invalid.push((path.clone(), e));
                continue;
            }
        }
        for job in &w.jobs {
            let request = Request {
                visibility: if facts.repo.public { Visibility::Public } else { Visibility::Private },
                pull_request: event.name.starts_with("pull_request"),
                fork: event.fork,
                writer: facts.who.writer,
                approved: facts.who.approved,
                uses_secrets: job.secrets || job.oidc || job.reusable.is_some(),
                deployment: job.environment.is_some(),
                mode: facts.settings.secret_mode.unwrap_or(facts.account_mode),
                own_devices_only: facts.settings.own_devices_only,
                allowance_left: facts.allowance_left,
            };
            let run = Run { id: facts.run_id + i as u64, number: facts.run_number + i as u64, attempt: 1, job: job.id.clone() };
            let mut context = context::context(facts.repo, &w, event, &run);
            if facts.settings.github_api {
                context.github["api_url"] = event::GITHUB_API.into();
            }
            jobs.push(Planned {
                workflow: w.path.clone(),
                workflow_digest: digest(bytes),
                workflow_name: w.name.clone(),
                job: job.id.clone(),
                needs: job.needs.clone(),
                runs_on: job.runs_on.clone(),
                environment: job.environment.clone(),
                reusable: job.reusable.clone(),
                oidc: job.oidc,
                audiences: job.audiences.clone(),
                decision: decide(request),
                context,
            });
        }
    }
    Plan { jobs, invalid }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ci_core::trigger::{RunsOn, Secrets};

    fn repo(public: bool) -> Repo {
        Repo { owner: "david".into(), name: "tool".into(), default_branch: "main".into(), public }
    }

    const CI: &[u8] = b"name: CI\non: [push, pull_request]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps: [{run: make test}]\n  release:\n    needs: test\n    environment: prod\n    runs-on: ubuntu-latest\n    steps: [{run: 'publish ${{ secrets.TOKEN }}'}]\n";

    fn facts<'a>(repo: &'a Repo, settings: &'a Settings, who: Who, left: bool) -> Facts<'a> {
        Facts { repo, settings, account_mode: SecretMode::Broker, who, allowance_left: left, run_id: 100, run_number: 1 }
    }

    #[test]
    fn folders() {
        let paths: Vec<String> = [".commonty/workflows/ci.yml", ".commonty/workflows/x/y.yml", ".commonty/workflows/n.yaml", ".commonty/workflows/readme.md", ".github/workflows/gh.yml"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(workflow_paths(DEFAULT_FOLDER, &paths), vec![".commonty/workflows/ci.yml", ".commonty/workflows/n.yaml"]);
        assert_eq!(workflow_paths(".github", &paths), vec![".github/workflows/gh.yml"]);
        for ok in [".commonty", ".github", "ci/flows"] {
            assert!(folder_ok(ok));
        }
        for bad in ["", "..", "a/../b", "/abs", "a//b", "a/b/c/d", "a b"] {
            assert!(!folder_ok(bad), "{bad}");
        }
    }

    #[test]
    fn owners_push_on_a_public_repository() {
        let r = repo(true);
        let s = Settings::default();
        let e = Event::push(&r, "refs/heads/main", event::ZERO, &"b".repeat(40), false, "david", None, vec![]);
        let p = plan(&facts(&r, &s, Who { writer: true, approved: false }, true), &[(".commonty/workflows/ci.yml".into(), CI.to_vec())], &e);
        assert!(p.invalid.is_empty());
        assert_eq!(p.jobs.len(), 2);
        assert!(p.jobs[0].decision == TriggerDecision::Run(RunsOn::AnyBox, Secrets::None));
        // the deploy job: an environment, so the owner's hardware, secrets brokered
        assert!(p.jobs[1].decision == TriggerDecision::Run(RunsOn::OwnerHardware, Secrets::Broker));
        assert_eq!(p.jobs[1].needs, vec!["test"]);
        assert_eq!(p.jobs[0].workflow_digest, digest(CI));
        // out of minutes: home
        let p = plan(&facts(&r, &s, Who { writer: true, approved: false }, false), &[(".commonty/workflows/ci.yml".into(), CI.to_vec())], &e);
        assert!(p.jobs[0].decision == TriggerDecision::Run(RunsOn::OwnerHardware, Secrets::None));
    }

    #[test]
    fn jobs_are_told_of_githubs_api_only_when_the_repository_says() {
        let r = repo(false);
        let e = Event::push(&r, "refs/heads/main", event::ZERO, &"b".repeat(40), false, "david", None, vec![]);
        for (github_api, url) in [(false, event::API), (true, event::GITHUB_API)] {
            let s = Settings { github_api, ..Settings::default() };
            let p = plan(&facts(&r, &s, Who { writer: true, approved: false }, true), &[(".commonty/workflows/ci.yml".into(), CI.to_vec())], &e);
            assert!(p.jobs.iter().all(|j| j.context.github["api_url"] == url));
        }
    }

    #[test]
    fn a_strangers_pull_request_waits_then_runs_without_secrets() {
        let r = repo(true);
        let s = Settings::default();
        let them = Repo { owner: "stranger".into(), ..r.clone() };
        let e = Event::pull_request(&r, false, "opened", 4, "t", "main", &"a".repeat(40), "x", &"b".repeat(40), Some(&them), false, "stranger", "stranger", None);
        let files = [(".commonty/workflows/ci.yml".to_string(), CI.to_vec())];
        let p = plan(&facts(&r, &s, Who { writer: false, approved: false }, true), &files, &e);
        assert!(p.jobs.iter().all(|j| j.decision == TriggerDecision::Wait));
        let p = plan(&facts(&r, &s, Who { writer: false, approved: true }, true), &files, &e);
        assert!(p.jobs[0].decision == TriggerDecision::Run(RunsOn::AnyBox, Secrets::None));
        assert!(p.jobs[1].decision == TriggerDecision::Run(RunsOn::OwnerHardware, Secrets::None));
    }

    #[test]
    fn invalid_workflows_are_listed_not_fatal() {
        let r = repo(false);
        let s = Settings::default();
        let e = Event::push(&r, "refs/heads/main", event::ZERO, &"b".repeat(40), false, "david", None, vec![]);
        let p = plan(
            &facts(&r, &s, Who { writer: true, approved: false }, true),
            &[(".commonty/workflows/bad.yml".into(), b"on: nope\njobs: {a: {}}".to_vec()), (".commonty/workflows/ci.yml".into(), CI.to_vec())],
            &e,
        );
        assert_eq!(p.invalid.len(), 1);
        assert!(p.jobs[0].decision == TriggerDecision::Run(RunsOn::OwnerHardware, Secrets::None));
    }
}

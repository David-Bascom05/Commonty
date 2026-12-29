// An event as a workflow sees it: GitHub's event name, activity type, ref
// and payload, made from Commonty's signed records (a tip record for a push,
// the Run button for workflow_dispatch, the clock for schedule, a pull
// request's records, ...), and whether a workflow's `on:` takes it.

use crate::glob::{self, Budget};
use crate::workflow::{default_types, Workflow};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const ZERO: &str = "0000000000000000000000000000000000000000";
pub const SERVER: &str = "https://git.commonty.org";
pub const API: &str = "https://git.commonty.org/api/v1";
/// GitHub's, given to the jobs of a private repository that asks for it
/// (`Settings::github_api`)
pub const GITHUB_API: &str = "https://api.github.com";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    /// the owner's username
    pub owner: String,
    pub name: String,
    pub default_branch: String,
    pub public: bool,
}

impl Repo {
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
    pub fn url(&self) -> String {
        format!("{SERVER}/{}/{}", self.owner, self.name)
    }
    fn json(&self) -> Value {
        json!({
            "name": self.name,
            "full_name": self.full_name(),
            "owner": { "login": self.owner, "name": self.owner },
            "private": !self.public,
            "visibility": if self.public { "public" } else { "private" },
            "default_branch": self.default_branch,
            "html_url": self.url(),
            "clone_url": format!("{}.git", self.url()),
            "url": format!("{API}/repos/{}", self.full_name()),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub action: Option<String>,
    /// github.ref: refs/heads/<b>, refs/tags/<t> or refs/pull/<n>/merge
    pub git_ref: String,
    /// github.sha: the commit the run checks out
    pub sha: String,
    /// pull requests: the base and head branch names
    pub base_ref: Option<String>,
    pub head_ref: Option<String>,
    /// the pull request's head is in another repository
    pub fork: bool,
    /// files changed (push: since `before`; pull requests: against the base).
    /// None when not known, which runs a `paths:` filtered workflow.
    pub changed: Option<Vec<String>>,
    pub cron: Option<String>,
    /// workflow_run: the workflow it follows and that run's branch
    pub after_workflow: Option<(String, String)>,
    pub actor: String,
    pub payload: Value,
}

fn sender(actor: &str) -> Value {
    json!({ "login": actor, "type": "User" })
}

fn branch_of(git_ref: &str) -> Option<&str> {
    git_ref.strip_prefix("refs/heads/")
}

fn tag_of(git_ref: &str) -> Option<&str> {
    git_ref.strip_prefix("refs/tags/")
}

impl Event {
    /// A branch or tag moved (a tip record). `before` is ZERO for a new ref.
    #[allow(clippy::too_many_arguments)]
    pub fn push(repo: &Repo, git_ref: &str, before: &str, after: &str, forced: bool, actor: &str, changed: Option<Vec<String>>, commits: Vec<Value>) -> Event {
        let head = commits.last().cloned().unwrap_or(Value::Null);
        Event {
            name: "push".into(),
            action: None,
            git_ref: git_ref.into(),
            sha: after.into(),
            base_ref: None,
            head_ref: None,
            fork: false,
            changed,
            cron: None,
            after_workflow: None,
            actor: actor.into(),
            payload: json!({
                "ref": git_ref,
                "before": before,
                "after": after,
                "created": before == ZERO,
                "deleted": after == ZERO,
                "forced": forced,
                "base_ref": Value::Null,
                "compare": format!("{}/compare/{}...{}", repo.url(), &before[..12.min(before.len())], &after[..12.min(after.len())]),
                "commits": commits,
                "head_commit": head,
                "pusher": { "name": actor },
                "repository": repo.json(),
                "sender": sender(actor),
            }),
        }
    }

    /// The Run button: `workflow_dispatch` on a branch or tag, typed inputs.
    pub fn dispatch(repo: &Repo, git_ref: &str, sha: &str, workflow_path: &str, inputs: &BTreeMap<String, String>, actor: &str) -> Event {
        Event {
            name: "workflow_dispatch".into(),
            action: None,
            git_ref: git_ref.into(),
            sha: sha.into(),
            base_ref: None,
            head_ref: None,
            fork: false,
            changed: None,
            cron: None,
            after_workflow: None,
            actor: actor.into(),
            payload: json!({
                "inputs": inputs,
                "ref": git_ref,
                "workflow": workflow_path,
                "repository": repo.json(),
                "sender": sender(actor),
            }),
        }
    }

    /// A cron line of the default branch's workflow fired.
    pub fn schedule(repo: &Repo, sha: &str, cron: &str) -> Event {
        let git_ref = format!("refs/heads/{}", repo.default_branch);
        Event {
            name: "schedule".into(),
            action: None,
            git_ref,
            sha: sha.into(),
            base_ref: None,
            head_ref: None,
            fork: false,
            changed: None,
            cron: Some(cron.into()),
            after_workflow: None,
            actor: repo.owner.clone(),
            payload: json!({ "schedule": cron, "repository": repo.json() }),
        }
    }

    /// A pull request's records: opened, synchronize (a new revision), ...
    /// The run checks out the head commit (Commonty merges on a device, so
    /// there is no merge commit to test; `refs/pull/<n>/head`).
    #[allow(clippy::too_many_arguments)]
    pub fn pull_request(repo: &Repo, target: bool, action: &str, number: u64, title: &str, base: &str, base_sha: &str, head: &str, head_sha: &str, head_repo: Option<&Repo>, draft: bool, author: &str, actor: &str, changed: Option<Vec<String>>) -> Event {
        let fork = head_repo.is_some_and(|h| h != repo);
        let head_repo_json = head_repo.unwrap_or(repo).json();
        let pr = json!({
            "number": number,
            "title": title,
            "state": if action == "closed" { "closed" } else { "open" },
            "draft": draft,
            "user": sender(author),
            "html_url": format!("{}/pulls/{number}", repo.url()),
            "head": { "ref": head, "sha": head_sha, "label": format!("{}:{head}", head_repo.unwrap_or(repo).owner), "repo": head_repo_json },
            "base": { "ref": base, "sha": base_sha, "label": format!("{}:{base}", repo.owner), "repo": repo.json() },
        });
        Event {
            name: if target { "pull_request_target" } else { "pull_request" }.into(),
            action: Some(action.into()),
            // pull_request_target runs the base branch's workflow on its tip
            git_ref: if target { format!("refs/heads/{base}") } else { format!("refs/pull/{number}/head") },
            sha: if target { base_sha.into() } else { head_sha.into() },
            base_ref: Some(base.into()),
            head_ref: Some(head.into()),
            fork,
            changed,
            cron: None,
            after_workflow: None,
            actor: actor.into(),
            payload: json!({
                "action": action,
                "number": number,
                "pull_request": pr,
                "repository": repo.json(),
                "sender": sender(actor),
            }),
        }
    }

    /// A merge queue candidate (git.md, Merge queue): the merge that lands
    /// if its checks pass, on `queue/<n>`.
    pub fn merge_group(repo: &Repo, git_ref: &str, sha: &str, base: &str, base_sha: &str, actor: &str, changed: Option<Vec<String>>) -> Event {
        Event {
            name: "merge_group".into(),
            action: Some("checks_requested".into()),
            git_ref: git_ref.into(),
            sha: sha.into(),
            base_ref: Some(base.into()),
            head_ref: branch_of(git_ref).map(str::to_string),
            fork: false,
            changed,
            cron: None,
            after_workflow: None,
            actor: actor.into(),
            payload: json!({
                "action": "checks_requested",
                "merge_group": {
                    "head_sha": sha, "head_ref": git_ref,
                    "base_sha": base_sha, "base_ref": format!("refs/heads/{base}"),
                },
                "repository": repo.json(),
                "sender": sender(actor),
            }),
        }
    }

    /// Another workflow's run requested, in progress or completed.
    #[allow(clippy::too_many_arguments)]
    pub fn workflow_run(repo: &Repo, action: &str, workflow: &str, run_id: u64, head_branch: &str, head_sha: &str, conclusion: Option<&str>, actor: &str) -> Event {
        Event {
            name: "workflow_run".into(),
            action: Some(action.into()),
            git_ref: format!("refs/heads/{}", repo.default_branch),
            sha: head_sha.into(),
            base_ref: None,
            head_ref: None,
            fork: false,
            changed: None,
            cron: None,
            after_workflow: Some((workflow.into(), head_branch.into())),
            actor: actor.into(),
            payload: json!({
                "action": action,
                "workflow_run": {
                    "id": run_id, "name": workflow, "head_branch": head_branch, "head_sha": head_sha,
                    "status": if action == "completed" { "completed" } else { action },
                    "conclusion": conclusion,
                },
                "workflow": { "name": workflow },
                "repository": repo.json(),
                "sender": sender(actor),
            }),
        }
    }

    /// Any other event (issues, issue_comment, release, label, ...), from its
    /// collaboration record: the payload in GitHub's shape, run on the
    /// default branch's tip as GitHub does.
    pub fn other(repo: &Repo, name: &str, action: Option<&str>, default_sha: &str, actor: &str, mut payload: Map<String, Value>) -> Event {
        if let Some(a) = action {
            payload.insert("action".into(), json!(a));
        }
        payload.insert("repository".into(), repo.json());
        payload.insert("sender".into(), sender(actor));
        // a release runs on its tag
        let git_ref = match (name, payload.get("release").and_then(|r| r.get("tag_name")).and_then(Value::as_str)) {
            ("release", Some(tag)) => format!("refs/tags/{tag}"),
            _ => format!("refs/heads/{}", repo.default_branch),
        };
        Event {
            name: name.into(),
            action: action.map(str::to_string),
            git_ref,
            sha: default_sha.into(),
            base_ref: None,
            head_ref: None,
            fork: false,
            changed: None,
            cron: None,
            after_workflow: None,
            actor: actor.into(),
            payload: Value::Object(payload),
        }
    }

    pub fn ref_name(&self) -> String {
        branch_of(&self.git_ref)
            .or_else(|| tag_of(&self.git_ref))
            .map(str::to_string)
            .unwrap_or_else(|| self.git_ref.trim_start_matches("refs/").to_string())
    }

    pub fn ref_type(&self) -> &'static str {
        if tag_of(&self.git_ref).is_some() {
            "tag"
        } else {
            "branch"
        }
    }
}

/// GitHub runs a `paths:` workflow without reading the filter when a diff
/// has more files than this; so do we.
pub const MOST_CHANGED: usize = 300;
/// matcher cells one event's filters may use (glob::Budget)
pub const FILTER_BUDGET: u64 = 50_000_000;

fn paths_ok(paths: &Option<Vec<String>>, ignore: &Option<Vec<String>>, changed: &Option<Vec<String>>, budget: &mut Budget) -> Result<bool, String> {
    let Some(changed) = changed else { return Ok(true) };
    if changed.len() > MOST_CHANGED {
        return Ok(true);
    }
    if let Some(p) = paths {
        for f in changed {
            if glob::included(p, f, budget)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    if let Some(p) = ignore {
        for f in changed {
            if !glob::any(p, f, budget)? {
                return Ok(true);
            }
        }
        // a push that changes nothing (a new branch at an old commit) runs
        return Ok(changed.is_empty());
    }
    Ok(true)
}

fn names_ok(only: &Option<Vec<String>>, ignore: &Option<Vec<String>>, name: &str, budget: &mut Budget) -> Result<bool, String> {
    if let Some(p) = only {
        return glob::included(p, name, budget);
    }
    if let Some(p) = ignore {
        return Ok(!glob::any(p, name, budget)?);
    }
    Ok(true)
}

/// Whether `workflow` runs for `event`, by its `on:` (GitHub's rules).
pub fn fires(workflow: &Workflow, event: &Event) -> Result<bool, String> {
    let Some(on) = workflow.trigger(&event.name) else { return Ok(false) };
    if event.name == "workflow_call" {
        return Ok(false);
    }
    if let Some(action) = &event.action {
        let types: Vec<&str> = match &on.types {
            Some(t) => t.iter().map(String::as_str).collect(),
            None => default_types(&event.name).map(|t| t.to_vec()).unwrap_or_default(),
        };
        if (on.types.is_some() || default_types(&event.name).is_some()) && !types.contains(&action.as_str()) {
            return Ok(false);
        }
    }
    let budget = &mut Budget::new(FILTER_BUDGET);
    let branch_filters = on.branches.is_some() || on.branches_ignore.is_some();
    let tag_filters = on.tags.is_some() || on.tags_ignore.is_some();
    match event.name.as_str() {
        "push" => {
            if event.sha == ZERO {
                return Ok(false);
            }
            if let Some(tag) = tag_of(&event.git_ref) {
                if tag_filters {
                    return names_ok(&on.tags, &on.tags_ignore, tag, budget);
                }
                // paths are not read for tags
                return Ok(!branch_filters);
            }
            let branch = branch_of(&event.git_ref).ok_or("push of something not a branch or tag")?;
            if branch_filters {
                if !names_ok(&on.branches, &on.branches_ignore, branch, budget)? {
                    return Ok(false);
                }
            } else if tag_filters {
                return Ok(false);
            }
            paths_ok(&on.paths, &on.paths_ignore, &event.changed, budget)
        }
        "pull_request" | "pull_request_target" => {
            let base = event.base_ref.as_deref().ok_or("pull request without a base")?;
            Ok(names_ok(&on.branches, &on.branches_ignore, base, budget)? && paths_ok(&on.paths, &on.paths_ignore, &event.changed, budget)?)
        }
        "workflow_run" => {
            let Some((name, branch)) = &event.after_workflow else { return Ok(false) };
            Ok(on.workflows.iter().any(|w| w == name) && names_ok(&on.branches, &on.branches_ignore, branch, budget)?)
        }
        "schedule" => Ok(event.cron.as_ref().is_some_and(|c| on.crons.contains(c))),
        _ => Ok(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::parse;

    fn repo() -> Repo {
        Repo { owner: "david".into(), name: "tool".into(), default_branch: "main".into(), public: true }
    }
    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";

    fn push(r: &str, changed: &[&str]) -> Event {
        Event::push(&repo(), r, A, B, false, "david", Some(changed.iter().map(|s| s.to_string()).collect()), vec![])
    }

    fn wf(on: &str) -> Workflow {
        parse(".commonty/workflows/ci.yml", format!("on:\n{on}\njobs: {{a: {{runs-on: x}}}}\n").as_bytes()).unwrap()
    }

    #[test]
    fn push_filters() {
        let w = wf("  push:\n    branches: [main]\n    paths: ['src/**']");
        assert!(fires(&w, &push("refs/heads/main", &["src/a.rs"])).unwrap());
        assert!(!fires(&w, &push("refs/heads/main", &["docs/a.md"])).unwrap());
        assert!(!fires(&w, &push("refs/heads/dev", &["src/a.rs"])).unwrap());
        // only branches: tags do not run
        assert!(!fires(&w, &push("refs/tags/v1", &[])).unwrap());
        let w = wf("  push:\n    tags: ['v*']");
        assert!(fires(&w, &push("refs/tags/v1.0", &[])).unwrap());
        assert!(!fires(&w, &push("refs/heads/main", &[])).unwrap());
        let w = wf("  push:\n    paths-ignore: ['docs/**']");
        assert!(!fires(&w, &push("refs/heads/x", &["docs/a"])).unwrap());
        assert!(fires(&w, &push("refs/heads/x", &["docs/a", "b"])).unwrap());
        // paths are not read for tags
        assert!(fires(&w, &push("refs/tags/v1", &["docs/a"])).unwrap());
        let w = wf("  push:");
        let mut deleted = push("refs/heads/x", &[]);
        deleted.sha = ZERO.into();
        assert!(!fires(&w, &deleted).unwrap());
    }

    #[test]
    fn pull_request_types_and_base() {
        let pr = |action: &str, base: &str| Event::pull_request(&repo(), false, action, 7, "t", base, A, "topic", B, None, false, "lingyun", "lingyun", None);
        let w = wf("  pull_request:\n    branches: [main]");
        assert!(fires(&w, &pr("opened", "main")).unwrap());
        assert!(fires(&w, &pr("synchronize", "main")).unwrap());
        assert!(!fires(&w, &pr("labeled", "main")).unwrap());
        assert!(!fires(&w, &pr("opened", "dev")).unwrap());
        let w = wf("  pull_request:\n    types: [labeled]");
        assert!(fires(&w, &pr("labeled", "dev")).unwrap());
        assert!(!fires(&w, &pr("opened", "dev")).unwrap());
        let e = pr("opened", "main");
        assert_eq!(e.git_ref, "refs/pull/7/head");
        assert_eq!(e.payload["pull_request"]["head"]["sha"], B);
    }

    #[test]
    fn schedule_dispatch_workflow_run() {
        let w = wf("  schedule:\n    - cron: '0 3 * * *'\n  workflow_dispatch:\n  workflow_run:\n    workflows: [Build]\n    branches: [main]");
        assert!(fires(&w, &Event::schedule(&repo(), A, "0 3 * * *")).unwrap());
        assert!(!fires(&w, &Event::schedule(&repo(), A, "0 4 * * *")).unwrap());
        assert!(fires(&w, &Event::dispatch(&repo(), "refs/heads/dev", A, &w.path, &BTreeMap::new(), "david")).unwrap());
        assert!(fires(&w, &Event::workflow_run(&repo(), "completed", "Build", 3, "main", A, Some("success"), "david")).unwrap());
        assert!(!fires(&w, &Event::workflow_run(&repo(), "completed", "Lint", 3, "main", A, None, "david")).unwrap());
        assert!(!fires(&w, &Event::workflow_run(&repo(), "completed", "Build", 3, "dev", A, None, "david")).unwrap());
    }

    #[test]
    fn collaboration_events() {
        let w = wf("  issues:\n    types: [opened]\n  release:\n    types: [published]");
        let issue = Event::other(&repo(), "issues", Some("opened"), A, "x", Map::new());
        assert!(fires(&w, &issue).unwrap());
        let closed = Event::other(&repo(), "issues", Some("closed"), A, "x", Map::new());
        assert!(!fires(&w, &closed).unwrap());
        let mut p = Map::new();
        p.insert("release".into(), json!({"tag_name": "v2"}));
        let release = Event::other(&repo(), "release", Some("published"), A, "x", p);
        assert_eq!(release.git_ref, "refs/tags/v2");
        assert!(fires(&w, &release).unwrap());
        assert!(!fires(&w, &push("refs/heads/main", &[])).unwrap());
    }
}

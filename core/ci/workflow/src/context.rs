// The `github` expression context of a run, filled as GitHub fills it, and
// how it reaches the engine. wrkflw makes its own `github.*` from the job's
// checkout and flat GITHUB_* variables (docs/design/ci.md, Engine: walls), so
// the guest gives it the repository's address as the checkout's origin, the
// actor as git's user.name, the ref and base branch as its flags, and the
// event payload as GITHUB_EVENT_* variables, which its expressions read for
// `github.event.*`.

use crate::event::{Event, Repo, API, SERVER};
use crate::workflow::Workflow;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: u64,
    pub number: u64,
    pub attempt: u64,
    pub job: String,
}

/// What the guest needs to give the engine the context: carried, signed, in
/// the job's input.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Context {
    /// the whole `github` context, GitHub's shape
    pub github: Value,
    /// GITHUB_EVENT_* for the engine's `github.event.*`
    pub env: BTreeMap<String, String>,
    pub origin: String,
    pub actor: String,
    /// `--tag` instead of `--branch` for a tag
    pub tag: Option<String>,
    pub base_branch: Option<String>,
    pub activity: Option<String>,
    pub changed: Option<Vec<String>>,
}

/// What a job's `if:`, matrix and names are read with: the run's `github`,
/// and `inputs` with a boolean or a number kept as one, as on GitHub
/// (`github.event.inputs` holds them as text)
pub fn roots(context: &Context, source: &[u8]) -> crate::expr::Contexts {
    use crate::workflow::InputKind;
    let mut c = crate::expr::Contexts::default();
    let mut inputs = context.github["event"]["inputs"].as_object().cloned().unwrap_or_default();
    if let Some(on) = crate::workflow::parse("run.yml", source).ok().as_ref().and_then(|w| w.trigger("workflow_dispatch")) {
        for i in &on.inputs {
            let Some(given) = inputs.get(&i.name).and_then(|v| v.as_str()) else { continue };
            let typed = match i.kind {
                InputKind::Boolean => Some(Value::Bool(given == "true")),
                InputKind::Number => given.parse::<serde_json::Number>().ok().map(Value::Number),
                _ => None,
            };
            if let Some(v) = typed {
                inputs.insert(i.name.clone(), v);
            }
        }
    }
    c.set("github", context.github.clone());
    c.set("inputs", Value::Object(inputs));
    c.set("vars", serde_json::json!({}));
    c
}

fn plain(s: &str, most: usize) -> bool {
    !s.is_empty() && s.len() <= most && !s.contains(['\0', '\n', '\r'])
}

impl Context {
    /// What the guest passes to git and the engine is plain: the event's
    /// variables only, names the engine reserves untouched, no NULs.
    pub fn valid(&self) -> bool {
        self.env.len() <= MOST_VARIABLES
            && self.env.iter().all(|(k, v)| {
                k.starts_with("GITHUB_EVENT_")
                    && k.len() <= 255
                    && k.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    && v.len() <= LONGEST_VALUE
                    && !v.contains('\0')
            })
            && self.origin.starts_with("https://")
            && plain(&self.origin, 512)
            && !self.origin.contains(char::is_whitespace)
            && plain(&self.actor, 100)
            && self.tag.as_deref().is_none_or(|t| plain(t, 255))
            && self.base_branch.as_deref().is_none_or(|t| plain(t, 255))
            && self.activity.as_deref().is_none_or(|t| plain(t, 64) && t.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            && self.changed.as_ref().is_none_or(|c| {
                c.len() <= 3000 && c.iter().all(|p| plain(p, 4096) && !p.starts_with('/') && !p.contains(','))
            })
    }
}

pub fn github(repo: &Repo, workflow: &Workflow, event: &Event, run: &Run) -> Value {
    let ref_name = event.ref_name();
    json!({
        "event_name": event.name,
        "event": event.payload,
        "event_path": "",
        "sha": event.sha,
        "ref": event.git_ref,
        "ref_name": ref_name,
        "ref_type": event.ref_type(),
        "ref_protected": false,
        "base_ref": event.base_ref.clone().unwrap_or_default(),
        "head_ref": event.head_ref.clone().unwrap_or_default(),
        "repository": repo.full_name(),
        "repository_owner": repo.owner,
        "repositoryUrl": format!("{}.git", repo.url()),
        "actor": event.actor,
        "triggering_actor": event.actor,
        "workflow": workflow.name,
        "workflow_ref": format!("{}/{}@{}", repo.full_name(), workflow.path, event.git_ref),
        "workflow_sha": event.sha,
        "job": run.job,
        "run_id": run.id.to_string(),
        "run_number": run.number.to_string(),
        "run_attempt": run.attempt.to_string(),
        "server_url": SERVER,
        "api_url": API,
        "graphql_url": "",
        "retention_days": "",
        "secret_source": "None",
        "action_path": "",
        "workspace": "",
    })
}

const MOST_VARIABLES: usize = 512;
const LONGEST_VALUE: usize = 4096;

fn flatten(prefix: &str, v: &Value, out: &mut BTreeMap<String, String>) {
    if out.len() >= MOST_VARIABLES {
        return;
    }
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                let key: String = k
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
                    .collect();
                flatten(&format!("{prefix}_{key}"), v, out);
            }
        }
        Value::Array(_) => {}
        Value::Null => {
            out.insert(prefix.into(), String::new());
        }
        Value::String(s) => {
            if s.len() <= LONGEST_VALUE && !s.contains('\0') {
                out.insert(prefix.into(), s.clone());
            }
        }
        other => {
            out.insert(prefix.into(), other.to_string());
        }
    }
}

pub fn context(repo: &Repo, workflow: &Workflow, event: &Event, run: &Run) -> Context {
    let mut env = BTreeMap::new();
    flatten("GITHUB_EVENT", &event.payload, &mut env);
    Context {
        github: github(repo, workflow, event, run),
        env,
        origin: format!("{}.git", repo.url()),
        actor: event.actor.clone(),
        tag: (event.ref_type() == "tag").then(|| event.ref_name()),
        base_branch: event.base_ref.clone(),
        activity: event.action.clone(),
        changed: event.changed.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::parse;

    #[test]
    fn pull_request_context() {
        let repo = Repo { owner: "david".into(), name: "tool".into(), default_branch: "main".into(), public: true };
        let w = parse(".commonty/workflows/ci.yml", b"name: CI\non: pull_request\njobs: {a: {}}").unwrap();
        let e = Event::pull_request(&repo, false, "opened", 12, "Fix", "main", &"a".repeat(40), "fix", &"b".repeat(40), None, false, "lingyun", "lingyun", None);
        let c = context(&repo, &w, &e, &Run { id: 9, number: 3, attempt: 1, job: "a".into() });
        assert_eq!(c.github["repository"], "david/tool");
        assert_eq!(c.github["event"]["pull_request"]["number"], 12);
        assert_eq!(c.github["head_ref"], "fix");
        assert_eq!(c.github["base_ref"], "main");
        assert_eq!(c.github["workflow_ref"], "david/tool/.commonty/workflows/ci.yml@refs/pull/12/head");
        assert_eq!(c.env["GITHUB_EVENT_PULL_REQUEST_NUMBER"], "12");
        assert_eq!(c.env["GITHUB_EVENT_ACTION"], "opened");
        assert_eq!(c.env["GITHUB_EVENT_PULL_REQUEST_HEAD_REPO_FULL_NAME"], "david/tool");
        assert_eq!(c.origin, "https://git.commonty.org/david/tool.git");
        assert_eq!(c.base_branch.as_deref(), Some("main"));
        assert!(c.tag.is_none());
        assert!(c.valid());
        let mut bad = c.clone();
        bad.env.insert("PATH".into(), "/evil".into());
        assert!(!bad.valid());
        let mut bad = c.clone();
        bad.changed = Some(vec!["a,b".into()]);
        assert!(!bad.valid());
    }
}

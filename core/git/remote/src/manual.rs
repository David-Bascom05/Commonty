// A workflow started by hand (`workflow_dispatch`, git.md Programs): its
// inputs checked against the workflow at the branch or tag asked for, its
// jobs put in this device's CI queue like a push's

use crate::app::Local;
use crate::dispatch::workflow_files;
use crate::repo;
use crate::storage::Storage;
use commonty_ci_workflow::event::{Event, Repo};
use commonty_ci_workflow::workflow::{self, InputKind, Workflow};
use serde_json::{json, Value};
use std::collections::BTreeMap;

// the repository, its copy, and the ref and commit a name means
struct At {
    repo: Repo,
    bare: std::path::PathBuf,
    git_ref: String,
    commit: String,
}

fn at(c: &mut dyn Storage, local: &Local, name: &str, asked: Option<&str>) -> Result<At, String> {
    let meta = repo::locate(c, name).0.map(|(_, m)| m).ok_or("no such repository")?;
    let (l, _) = local.fill(c, name)?;
    let bare = local.bare(name);
    let asked = asked.unwrap_or(&meta.default_branch);
    let git_ref = [asked.to_string(), format!("refs/heads/{asked}"), format!("refs/tags/{asked}")]
        .into_iter()
        .find(|r| (r.starts_with("refs/heads/") || r.starts_with("refs/tags/")) && l.target(r).is_some())
        .ok_or("no such branch or tag")?;
    let target = l.target(&git_ref).ok_or("no such branch or tag")?;
    let commit = crate::gitcli::Git::at(&bare).rev_parse(&format!("{target}^{{commit}}"))?;
    let repo = Repo { owner: local.username.clone(), name: name.into(), default_branch: meta.default_branch.clone(), public: meta.public };
    Ok(At { repo, bare, git_ref, commit })
}

// the workflows there that can be started by hand
fn by_hand(a: &At) -> Result<Vec<(String, Workflow)>, String> {
    let folder = commonty_ci_workflow::Settings::default().folder;
    Ok(workflow_files(&a.bare, &a.commit, &folder)?
        .into_iter()
        .filter_map(|(path, bytes)| workflow::parse(&path, &bytes).ok().map(|w| (path, w)))
        .filter(|(_, w)| w.trigger("workflow_dispatch").is_some())
        .collect())
}

/// The workflows of a branch or tag (the default branch) that can be started
/// by hand, with their inputs
pub fn workflows(c: &mut dyn Storage, local: &Local, repo: &str, asked: Option<&str>) -> Result<Value, String> {
    let a = at(c, local, repo, asked)?;
    let list: Vec<Value> = by_hand(&a)?
        .into_iter()
        .map(|(path, w)| {
            let inputs: Vec<Value> = w.trigger("workflow_dispatch").into_iter().flat_map(|on| &on.inputs).map(|i| {
                let (kind, options) = match &i.kind {
                    InputKind::String => ("string", vec![]),
                    InputKind::Boolean => ("boolean", vec![]),
                    InputKind::Number => ("number", vec![]),
                    InputKind::Choice(o) => ("choice", o.clone()),
                    InputKind::Environment => ("environment", vec![]),
                };
                json!({ "name": i.name, "description": i.description, "required": i.required, "default": i.default, "type": kind, "options": options })
            }).collect();
            json!({ "workflow": path, "name": w.name, "inputs": inputs })
        })
        .collect();
    Ok(Value::Array(list))
}

/// Starts `workflow` (its path, or its file's name) on a branch or tag
pub fn start(c: &mut dyn Storage, local: &Local, repo: &str, workflow: &str, asked: Option<&str>, given: &BTreeMap<String, String>) -> Result<Value, String> {
    let a = at(c, local, repo, asked)?;
    let (path, w) = by_hand(&a)?
        .into_iter()
        .find(|(path, _)| path == workflow || path.rsplit('/').next() == Some(workflow))
        .ok_or("no such workflow that can be started by hand there")?;
    let on = w.trigger("workflow_dispatch").ok_or("not started by hand")?;
    let inputs = workflow::dispatch_inputs(on, given)?;
    let event = Event::dispatch(&a.repo, &a.git_ref, &a.commit, &path, &inputs, &local.username);
    // a new failure of this commit is said again
    crate::dispatch::Queue::at(&local.dir).runs().forget(repo, &a.commit)?;
    let jobs = crate::queue::raise_events(c, local, repo, &a.repo, &a.bare, vec![event], None, None, None)?;
    if jobs == 0 {
        return Err("it started no job: see the workflow".into());
    }
    Ok(json!({ "queued": jobs, "workflow": path, "commit": a.commit }))
}

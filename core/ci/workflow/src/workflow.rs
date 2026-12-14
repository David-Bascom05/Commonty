// A workflow file read for what decides whether and how it runs: its `on:`
// (every GitHub Actions event, with filters), its jobs' names, `runs-on`,
// `environment`, and whether they read secrets. Running the steps is the
// engine's (wrkflw in the job's VM).

use crate::cron::Cron;
use crate::glob;
use yaml_serde::Value;
use std::collections::BTreeMap;

/// Every event GitHub Actions has, with the activity types a workflow may
/// filter on (empty: the event has none). docs/design/ci.md, Triggers.
pub const EVENTS: &[(&str, &[&str])] = &[
    ("branch_protection_rule", &["created", "edited", "deleted"]),
    ("check_run", &["created", "rerequested", "completed", "requested_action"]),
    ("check_suite", &["completed"]),
    ("create", &[]),
    ("delete", &[]),
    ("deployment", &[]),
    ("deployment_status", &[]),
    ("discussion", &["created", "edited", "deleted", "transferred", "pinned", "unpinned", "labeled", "unlabeled", "locked", "unlocked", "category_changed", "answered", "unanswered"]),
    ("discussion_comment", &["created", "edited", "deleted"]),
    ("fork", &[]),
    ("gollum", &[]),
    ("issue_comment", &["created", "edited", "deleted"]),
    ("issues", &["opened", "edited", "deleted", "transferred", "pinned", "unpinned", "closed", "reopened", "assigned", "unassigned", "labeled", "unlabeled", "locked", "unlocked", "milestoned", "demilestoned", "typed", "untyped"]),
    ("label", &["created", "edited", "deleted"]),
    ("merge_group", &["checks_requested"]),
    ("milestone", &["created", "closed", "opened", "edited", "deleted"]),
    ("page_build", &[]),
    ("public", &[]),
    ("pull_request", PULL_REQUEST_TYPES),
    ("pull_request_review", &["submitted", "edited", "dismissed"]),
    ("pull_request_review_comment", &["created", "edited", "deleted"]),
    ("pull_request_target", PULL_REQUEST_TYPES),
    ("push", &[]),
    ("registry_package", &["published", "updated"]),
    ("release", &["published", "unpublished", "created", "edited", "deleted", "prereleased", "released"]),
    ("repository_dispatch", &[]),
    ("schedule", &[]),
    ("status", &[]),
    ("watch", &["started"]),
    ("workflow_call", &[]),
    ("workflow_dispatch", &[]),
    ("workflow_run", &["completed", "requested", "in_progress"]),
    ("member", &["added", "removed", "edited"]),
];

const PULL_REQUEST_TYPES: &[&str] = &[
    "assigned", "unassigned", "labeled", "unlabeled", "opened", "edited", "closed", "reopened",
    "synchronize", "converted_to_draft", "locked", "unlocked", "enqueued", "dequeued",
    "milestoned", "demilestoned", "ready_for_review", "review_requested",
    "review_request_removed", "auto_merge_enabled", "auto_merge_disabled",
];

/// What runs when a workflow names an event without `types:` (GitHub's
/// defaults); None means every type.
pub fn default_types(event: &str) -> Option<&'static [&'static str]> {
    match event {
        "pull_request" | "pull_request_target" => Some(&["opened", "synchronize", "reopened"]),
        "merge_group" => Some(&["checks_requested"]),
        _ => None,
    }
}

pub fn known(event: &str) -> bool {
    EVENTS.iter().any(|(e, _)| *e == event)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputKind {
    String,
    Boolean,
    Number,
    Choice(Vec<String>),
    Environment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchInput {
    pub name: String,
    pub description: String,
    pub required: bool,
    pub default: Option<String>,
    pub kind: InputKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct On {
    pub event: String,
    pub types: Option<Vec<String>>,
    pub branches: Option<Vec<String>>,
    pub branches_ignore: Option<Vec<String>>,
    pub tags: Option<Vec<String>>,
    pub tags_ignore: Option<Vec<String>>,
    pub paths: Option<Vec<String>>,
    pub paths_ignore: Option<Vec<String>>,
    pub crons: Vec<String>,
    pub inputs: Vec<DispatchInput>,
    /// workflow_run: the workflows (by name) it follows
    pub workflows: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub name: Option<String>,
    pub runs_on: Vec<String>,
    pub environment: Option<String>,
    pub needs: Vec<String>,
    /// a `uses:` at the job level: a reusable workflow
    pub reusable: Option<String>,
    /// reads `secrets.*` other than GITHUB_TOKEN, or inherits secrets
    pub secrets: bool,
    pub oidc: bool,
    /// literal `with: audience:` values of its steps: the only audiences
    /// its OIDC grant may name besides the default
    pub audiences: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workflow {
    pub path: String,
    pub name: String,
    pub on: Vec<On>,
    pub jobs: Vec<Job>,
}

fn strings(v: &Value, what: &str) -> Result<Vec<String>, String> {
    match v {
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Sequence(items) => items
            .iter()
            .map(|i| match i {
                Value::String(s) => Ok(s.clone()),
                Value::Number(n) => Ok(n.to_string()),
                Value::Bool(b) => Ok(b.to_string()),
                _ => Err(format!("{what}: a list of strings")),
            })
            .collect(),
        Value::Null => Ok(vec![]),
        _ => Err(format!("{what}: a string or a list")),
    }
}

fn get<'a>(map: &'a yaml_serde::Mapping, key: &str) -> Option<&'a Value> {
    map.get(Value::String(key.into()))
}

/// patterns in one filter list (glob.rs keeps each one cheap)
pub const MOST_PATTERNS: usize = 256;

fn filters(map: &yaml_serde::Mapping, key: &str, event: &str) -> Result<Option<Vec<String>>, String> {
    let Some(v) = get(map, key) else { return Ok(None) };
    let list = strings(v, &format!("on.{event}.{key}"))?;
    if list.len() > MOST_PATTERNS {
        return Err(format!("on.{event}.{key}: at most {MOST_PATTERNS} patterns"));
    }
    for p in &list {
        glob::check(p).map_err(|e| format!("on.{event}.{key}: {p}: {e}"))?;
    }
    Ok(Some(list))
}

fn input(name: &str, v: &Value) -> Result<DispatchInput, String> {
    let map = v.as_mapping();
    let text = |k: &str| -> Option<String> {
        map.and_then(|m| get(m, k)).and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Bool(b) => Some(b.to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
    };
    let kind = match text("type").as_deref() {
        None | Some("string") => InputKind::String,
        Some("boolean") => InputKind::Boolean,
        Some("number") => InputKind::Number,
        Some("environment") => InputKind::Environment,
        Some("choice") => {
            let options = map
                .and_then(|m| get(m, "options"))
                .map(|o| strings(o, "options"))
                .transpose()?
                .unwrap_or_default();
            if options.is_empty() {
                return Err(format!("input {name}: a choice needs options"));
            }
            InputKind::Choice(options)
        }
        Some(other) => return Err(format!("input {name}: unknown type {other}")),
    };
    Ok(DispatchInput {
        name: name.into(),
        description: text("description").unwrap_or_default(),
        required: map.and_then(|m| get(m, "required")).and_then(Value::as_bool).unwrap_or(false),
        default: text("default"),
        kind,
    })
}

fn on_entry(event: &str, body: &Value) -> Result<On, String> {
    if !known(event) {
        return Err(format!("unknown event: {event}"));
    }
    let mut on = On { event: event.into(), ..On::default() };
    let empty = yaml_serde::Mapping::new();
    let map = match body {
        Value::Null => &empty,
        Value::Mapping(m) => m,
        Value::Sequence(items) if event == "schedule" => {
            for item in items {
                let cron = item
                    .as_mapping()
                    .and_then(|m| get(m, "cron"))
                    .and_then(Value::as_str)
                    .ok_or("on.schedule: a list of { cron: ... }")?;
                Cron::parse(cron)?;
                on.crons.push(cron.into());
            }
            if on.crons.is_empty() {
                return Err("on.schedule: no cron line".into());
            }
            return Ok(on);
        }
        _ => return Err(format!("on.{event}: a mapping")),
    };
    if let Some(types) = get(map, "types") {
        let types = strings(types, &format!("on.{event}.types"))?;
        let allowed = EVENTS.iter().find(|(e, _)| *e == event).map(|(_, t)| *t).unwrap_or(&[]);
        if let Some(bad) = types.iter().find(|t| !allowed.contains(&t.as_str())) {
            return Err(format!("on.{event}.types: {event} has no type {bad}"));
        }
        on.types = Some(types);
    }
    on.branches = filters(map, "branches", event)?;
    on.branches_ignore = filters(map, "branches-ignore", event)?;
    on.tags = filters(map, "tags", event)?;
    on.tags_ignore = filters(map, "tags-ignore", event)?;
    on.paths = filters(map, "paths", event)?;
    on.paths_ignore = filters(map, "paths-ignore", event)?;
    for (a, b, what) in [
        (&on.branches, &on.branches_ignore, "branches"),
        (&on.tags, &on.tags_ignore, "tags"),
        (&on.paths, &on.paths_ignore, "paths"),
    ] {
        if a.is_some() && b.is_some() {
            return Err(format!("on.{event}: {what} and {what}-ignore together"));
        }
    }
    if let Some(inputs) = get(map, "inputs").and_then(Value::as_mapping) {
        if inputs.len() > 25 {
            return Err(format!("on.{event}: at most 25 inputs"));
        }
        for (k, v) in inputs {
            let name = k.as_str().ok_or("input names are strings")?;
            on.inputs.push(input(name, v)?);
        }
    }
    if let Some(w) = get(map, "workflows") {
        on.workflows = strings(w, "on.workflow_run.workflows")?;
    }
    if event == "workflow_run" && on.workflows.is_empty() {
        return Err("on.workflow_run needs workflows".into());
    }
    Ok(on)
}

fn mentions_secrets(v: &Value) -> bool {
    match v {
        Value::String(s) => {
            let mut rest = s.as_str();
            while let Some(i) = rest.find("secrets.") {
                let after = &rest[i + 8..];
                let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.eq_ignore_ascii_case("GITHUB_TOKEN") {
                    return true;
                }
                rest = after;
            }
            s.contains("secrets[") || s.contains("toJSON(secrets)") || s.contains("toJson(secrets)")
        }
        Value::Sequence(items) => items.iter().any(mentions_secrets),
        Value::Mapping(m) => m.iter().any(|(k, v)| k.as_str() == Some("secrets") && v.as_str() == Some("inherit") || mentions_secrets(v)),
        Value::Tagged(t) => mentions_secrets(&t.value),
        _ => false,
    }
}

fn audiences(job: &yaml_serde::Mapping) -> Vec<String> {
    let mut out: Vec<String> = get(job, "steps")
        .and_then(Value::as_sequence)
        .map(|steps| {
            steps
                .iter()
                .filter_map(|s| s.as_mapping().and_then(|m| get(m, "with")).and_then(Value::as_mapping))
                .filter_map(|w| get(w, "audience").and_then(Value::as_str))
                .filter(|a| !a.contains("${{") && !a.is_empty() && a.len() <= 256)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out.dedup();
    out.truncate(8);
    out
}

fn oidc(map: &yaml_serde::Mapping) -> bool {
    match get(map, "permissions") {
        Some(Value::Mapping(p)) => get(p, "id-token").and_then(Value::as_str) == Some("write"),
        Some(Value::String(s)) => s == "write-all",
        _ => false,
    }
}

pub fn parse(path: &str, bytes: &[u8]) -> Result<Workflow, String> {
    if bytes.len() > 1024 * 1024 {
        return Err(format!("{path}: over 1 MB"));
    }
    let doc: Value = yaml_serde::from_slice(bytes).map_err(|e| format!("{path}: {e}"))?;
    let root = doc.as_mapping().ok_or_else(|| format!("{path}: not a mapping"))?;
    // YAML 1.1 reads a bare `on` key as true
    let on_value = get(root, "on")
        .or_else(|| root.get(Value::Bool(true)))
        .ok_or_else(|| format!("{path}: no on:"))?;
    let mut on = Vec::new();
    match on_value {
        Value::String(e) => on.push(on_entry(e, &Value::Null)?),
        Value::Sequence(items) => {
            for e in items {
                on.push(on_entry(e.as_str().ok_or("on: a list of event names")?, &Value::Null)?);
            }
        }
        Value::Mapping(m) => {
            for (k, v) in m {
                on.push(on_entry(k.as_str().ok_or("on: event names are strings")?, v)?);
            }
        }
        _ => return Err(format!("{path}: on: an event, a list or a mapping")),
    }
    let workflow_oidc = oidc(root);
    let mut jobs = Vec::new();
    let job_map = get(root, "jobs").and_then(Value::as_mapping).ok_or_else(|| format!("{path}: no jobs"))?;
    for (k, v) in job_map {
        let id = k.as_str().ok_or("job ids are strings")?.to_string();
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') || id.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
            return Err(format!("{path}: bad job id {id}"));
        }
        let m = v.as_mapping().ok_or_else(|| format!("{path}: job {id} is not a mapping"))?;
        let runs_on = match get(m, "runs-on") {
            None => vec![],
            Some(Value::Mapping(g)) => get(g, "labels").map(|l| strings(l, "runs-on.labels")).transpose()?.unwrap_or_default(),
            Some(v) => strings(v, "runs-on")?,
        };
        let environment = match get(m, "environment") {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Mapping(e)) => get(e, "name").and_then(Value::as_str).map(str::to_string),
            Some(_) => return Err(format!("{path}: job {id}: environment")),
        };
        jobs.push(Job {
            name: get(m, "name").and_then(Value::as_str).map(str::to_string),
            runs_on,
            environment,
            needs: get(m, "needs").map(|n| strings(n, "needs")).transpose()?.unwrap_or_default(),
            reusable: get(m, "uses").and_then(Value::as_str).map(str::to_string),
            secrets: mentions_secrets(v) || get(root, "env").is_some_and(mentions_secrets),
            oidc: workflow_oidc || oidc(m),
            audiences: audiences(m),
            id,
        });
    }
    if jobs.is_empty() {
        return Err(format!("{path}: no jobs"));
    }
    let ids: Vec<&str> = jobs.iter().map(|j| j.id.as_str()).collect();
    for j in &jobs {
        if let Some(n) = j.needs.iter().find(|n| !ids.contains(&n.as_str())) {
            return Err(format!("{path}: job {} needs unknown job {n}", j.id));
        }
    }
    let name = get(root, "name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| path.to_string());
    Ok(Workflow { path: path.into(), name, on, jobs })
}

impl Workflow {
    pub fn trigger(&self, event: &str) -> Option<&On> {
        self.on.iter().find(|o| o.event == event)
    }
}

/// Typed `workflow_dispatch` inputs, checked against the workflow: unknown
/// names refused, required ones present, defaults filled, types held.
pub fn dispatch_inputs(on: &On, given: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    if let Some(unknown) = given.keys().find(|k| !on.inputs.iter().any(|i| &i.name == *k)) {
        return Err(format!("no input named {unknown}"));
    }
    let mut out = BTreeMap::new();
    for i in &on.inputs {
        let value = match given.get(&i.name).or(i.default.as_ref()) {
            Some(v) => v.clone(),
            None if i.required => return Err(format!("input {} is required", i.name)),
            None => match i.kind {
                InputKind::Boolean => "false".into(),
                _ => String::new(),
            },
        };
        match &i.kind {
            InputKind::Boolean if value != "true" && value != "false" => return Err(format!("input {}: true or false", i.name)),
            InputKind::Number if !value.is_empty() && value.parse::<f64>().is_err() => return Err(format!("input {}: a number", i.name)),
            InputKind::Choice(options) if !options.contains(&value) => return Err(format!("input {}: one of {}", i.name, options.join(", "))),
            _ => {}
        }
        if value.len() > 65_535 {
            return Err(format!("input {}: too long", i.name));
        }
        out.insert(i.name.clone(), value);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // a key given twice is refused, never one of them taken: what checks a
    // step's `uses:` and what runs it must read the same document
    #[test]
    fn a_key_given_twice_is_refused() {
        let twice = b"on: push\njobs:\n  a:\n    runs-on: x\n    steps:\n      - uses: ./.commonty/actions/ok\n        uses: evil/action@main\n";
        assert!(parse("a.yml", twice).unwrap_err().contains("duplicate entry"));
        assert!(crate::actions::all_of(twice).is_err());
        assert!(parse("a.yml", b"on: push\non: pull_request\njobs: {a: {runs-on: x}}\n").is_err());
    }

    #[test]
    fn every_shape_of_on() {
        let w = parse("a.yml", b"on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps: []\n").unwrap();
        assert_eq!(w.on[0].event, "push");
        let w = parse("a.yml", b"on: [push, pull_request]\njobs: {a: {runs-on: x}}\n").unwrap();
        assert_eq!(w.on.len(), 2);
        let w = parse(
            "a.yml",
            br#"
name: CI
on:
  push:
    branches: [main, 'releases/**']
    paths-ignore: ['docs/**']
  pull_request:
    types: [opened, labeled]
  schedule:
    - cron: '30 5 * * 1'
  workflow_dispatch:
    inputs:
      level:
        type: choice
        options: [info, debug]
        default: info
      dry:
        type: boolean
  workflow_run:
    workflows: [Build]
    types: [completed]
permissions:
  id-token: write
jobs:
  build:
    runs-on: [self-hosted, linux]
    steps:
      - run: echo ${{ secrets.GITHUB_TOKEN }}
  deploy:
    needs: build
    environment: production
    runs-on: ubuntu-latest
    steps:
      - run: deploy --key ${{ secrets.KEY }}
      - uses: aws-actions/configure-aws-credentials@v4
        with:
          audience: sts.amazonaws.com
"#,
        )
        .unwrap();
        assert_eq!(w.name, "CI");
        assert_eq!(w.on.len(), 5);
        assert_eq!(w.trigger("schedule").unwrap().crons, vec!["30 5 * * 1"]);
        assert!(!w.jobs[0].secrets);
        assert!(w.jobs[1].secrets);
        assert!(w.jobs[0].oidc);
        assert_eq!(w.jobs[1].audiences, vec!["sts.amazonaws.com"]);
        assert_eq!(w.jobs[1].environment.as_deref(), Some("production"));
        let on = w.trigger("workflow_dispatch").unwrap();
        let got = dispatch_inputs(on, &BTreeMap::new()).unwrap();
        assert_eq!(got["level"], "info");
        assert_eq!(got["dry"], "false");
        let mut bad = BTreeMap::new();
        bad.insert("level".to_string(), "loud".to_string());
        assert!(dispatch_inputs(on, &bad).is_err());
        bad.clear();
        bad.insert("nope".to_string(), "1".to_string());
        assert!(dispatch_inputs(on, &bad).is_err());
    }

    #[test]
    fn refused() {
        for bad in [
            "on: nonsense\njobs: {a: {}}",
            "on: {push: {branches: [a], branches-ignore: [b]}}\njobs: {a: {}}",
            "on: {pull_request: {types: [pushed]}}\njobs: {a: {}}",
            "on: {schedule: [{cron: '* * * * *'}]}\njobs: {a: {}}",
            "on: push\njobs: {}",
            "on: push\njobs: {a: {needs: b}}",
            "on: {workflow_run: {}}\njobs: {a: {}}",
            "on: {push: {branches: ['[a']}}\njobs: {a: {}}",
        ] {
            assert!(parse("x.yml", bad.as_bytes()).is_err(), "{bad}");
        }
    }
}

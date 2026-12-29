// A workflow run's jobs as a graph, held on the device that dispatches it:
// which job may start once the ones it `needs` are done, its `if:`, its
// matrix (from a list or from a job's output through fromJSON), max-parallel
// and fail-fast, and the outputs later jobs read. Each job VM is given one
// job and one leg; what it cannot know (`needs`, `matrix`, `inputs`) is
// carried in its signed input (`Resolved`) and filled in by the guest.
// GitHub's rules throughout.

use crate::expr::{self, Contexts, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use yaml_serde::Value as Yaml;

/// GitHub's own limit
pub const MOST_LEGS: usize = 256;
pub const MOST_JOBS: usize = 256;
/// One job's outputs, as GitHub limits them
pub const MOST_OUTPUT_BYTES: usize = 1 << 20;
/// GitHub's default `timeout-minutes`, where a job writes none
pub const DEFAULT_TIMEOUT_MINUTES: u64 = 360;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Conclusion {
    Success,
    Failure,
    Cancelled,
    Skipped,
}

impl Conclusion {
    pub fn word(self) -> &'static str {
        match self {
            Conclusion::Success => "success",
            Conclusion::Failure => "failure",
            Conclusion::Cancelled => "cancelled",
            Conclusion::Skipped => "skipped",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leg {
    pub matrix: Map<String, Value>,
    pub started: bool,
    pub done: Option<Conclusion>,
    #[serde(default)]
    pub outputs: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum JobState {
    /// jobs it needs are not done
    Waiting,
    Legs(Vec<Leg>),
    /// its `if:` was false, or a job it needs did not succeed
    Skipped,
    /// never started: the run stopped at another job's failure
    Stopped,
    /// it could not be worked out (why)
    Invalid(String),
}

/// Where a run is: kept by the dispatcher between jobs
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub jobs: BTreeMap<String, JobState>,
    #[serde(default)]
    pub cancelled: bool,
    /// stop the other jobs once one that counts fails (`on_failure`)
    #[serde(default)]
    pub stop_on_failure: bool,
    /// the first job that counts and has failed: the run has, from then on
    #[serde(default)]
    pub failed: Option<String>,
}

/// What a job's VM is told that it cannot work out itself
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolved {
    /// the leg's name, when not the job's id: what its check is called
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// `needs.<job>.{result,outputs}` of the jobs it names
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub needs: Map<String, Value>,
    /// this leg's matrix values
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub matrix: Map<String, Value>,
    /// workflow_dispatch's inputs
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub inputs: Map<String, Value>,
    /// the commit, beside the source in its bundle, holding what the run's
    /// finished jobs uploaded: a folder an artifact
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<String>,
}

/// One job leg that may start now
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub job: String,
    pub leg: usize,
    /// GitHub's name for it: the job's `name:`, or its id with the leg
    pub name: String,
    pub runs_on: Vec<String>,
    pub environment: Option<String>,
    /// `timeout-minutes`, where the job writes one
    pub timeout_minutes: Option<u64>,
    pub concurrency: Option<Concurrency>,
    pub resolved: Resolved,
}

/// `concurrency:`, of a workflow or a job: one of a group runs and at most
/// one more waits; `cancel` stops the running one for a newer
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Concurrency {
    pub group: String,
    #[serde(default)]
    pub cancel: bool,
}

// group names are read without case, as on GitHub
fn group_of(v: &Yaml, c: &Contexts) -> Result<Option<Concurrency>, String> {
    let (group, cancel) = match v {
        Yaml::Mapping(m) => (get(m, "group").and_then(scalar), get(m, "cancel-in-progress")),
        v => (scalar(v), None),
    };
    let Some(group) = group else { return Err("concurrency: no group".into()) };
    let group = expr::interpolate(&group, c)?.to_lowercase();
    let cancel = match cancel {
        Some(v) => matches!(json(v, c, 0)?, Value::Bool(true)),
        None => false,
    };
    Ok((!group.is_empty()).then_some(Concurrency { group, cancel }))
}

/// GitHub's name for one leg of a job: its `name:`, or its id with the leg
fn leg_name(node: &Node, matrix: &Map<String, Value>, c: &Contexts) -> Result<String, String> {
    Ok(match get(node.body, "name").and_then(scalar) {
        Some(n) if n.contains("${{") => expr::interpolate(&n, c)?,
        given => {
            let base = given.unwrap_or_else(|| node.id.clone());
            if matrix.is_empty() {
                return Ok(base);
            }
            let values: Vec<String> = matrix.values().map(expr::text).collect();
            format!("{base} ({})", values.join(", "))
        }
    })
}

/// A job as the workflow writes it, for a page that draws the run
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub id: String,
    pub needs: Vec<String>,
    /// its `name:` unevaluated, or its id
    pub name: String,
    pub matrix: bool,
}

impl Shape {
    /// How well a finished leg's name fits this job: None when it is not of
    /// it, else how much of the name the workflow itself writes
    pub fn fits(&self, leg: &str) -> Option<usize> {
        let mut parts = Vec::new();
        let mut rest = self.name.as_str();
        while let Some((before, after)) = rest.split_once("${{") {
            parts.push(before);
            rest = after.split_once("}}")?.1;
        }
        parts.push(rest);
        if parts.len() == 1 {
            let legs = self.matrix && leg.strip_prefix(rest).is_some_and(|l| l.starts_with(" (") && l.ends_with(')'));
            // the whole name beats another job's pattern
            return (leg == rest || legs).then_some(if leg == rest { usize::MAX } else { rest.len() });
        }
        let (first, last) = (parts[0], parts[parts.len() - 1]);
        let mut middle = leg.strip_prefix(first)?.strip_suffix(last)?;
        for part in &parts[1..parts.len() - 1] {
            middle = &middle[middle.find(part)? + part.len()..];
        }
        Some(parts.iter().map(|p| p.len()).sum())
    }
}

struct Node<'a> {
    id: String,
    body: &'a yaml_serde::Mapping,
    needs: Vec<String>,
}

pub struct Graph {
    jobs: Yaml,
    concurrency: Option<Yaml>,
}

fn get<'a>(map: &'a yaml_serde::Mapping, key: &str) -> Option<&'a Yaml> {
    map.get(Yaml::String(key.into()))
}

fn scalar(v: &Yaml) -> Option<String> {
    match v {
        Yaml::String(s) => Some(s.clone()),
        Yaml::Bool(b) => Some(b.to_string()),
        Yaml::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A YAML value as JSON, its strings' expressions evaluated; one string that
/// is one expression takes the expression's value (a list, an object)
fn json(v: &Yaml, c: &Contexts, depth: usize) -> Result<Value, String> {
    if depth > 32 {
        return Err("nested too deeply".into());
    }
    Ok(match v {
        Yaml::Null => Value::Null,
        Yaml::Bool(b) => Value::Bool(*b),
        Yaml::Number(n) => n
            .as_i64()
            .map(Value::from)
            .or_else(|| n.as_f64().and_then(serde_json::Number::from_f64).map(Value::Number))
            .ok_or("a number out of range")?,
        Yaml::String(s) => expr::value_of(s, c)?,
        Yaml::Sequence(items) => Value::Array(items.iter().map(|i| json(i, c, depth + 1)).collect::<Result<_, _>>()?),
        Yaml::Mapping(m) => {
            let mut out = Map::new();
            for (k, v) in m {
                out.insert(scalar(k).ok_or("a key that is not a string")?, json(v, c, depth + 1)?);
            }
            Value::Object(out)
        }
        Yaml::Tagged(_) => return Err("YAML tags are not read".into()),
    })
}

/// GitHub's matrix: the product of the lists (in the order written), less
/// `exclude`, with `include` adding to the combinations it does not change
/// or as ones of its own
fn legs(matrix: &Yaml, c: &Contexts) -> Result<Vec<Map<String, Value>>, String> {
    // the axes in the order written
    let entries: Vec<(String, Value)> = match matrix {
        Yaml::Mapping(m) => m
            .iter()
            .map(|(k, v)| Ok((scalar(k).ok_or("matrix keys are strings")?, json(v, c, 0)?)))
            .collect::<Result<_, String>>()?,
        other => match json(other, c, 0)? {
            Value::Object(o) => o.into_iter().collect(),
            _ => return Err("the matrix is not a mapping".into()),
        },
    };
    let list = |name: &str| -> Result<Vec<Map<String, Value>>, String> {
        match entries.iter().find(|(k, _)| k == name) {
            None => Ok(vec![]),
            Some((_, Value::Array(a))) => a
                .iter()
                .map(|v| v.as_object().cloned().ok_or_else(|| format!("matrix.{name}: a list of mappings")))
                .collect(),
            Some(_) => Err(format!("matrix.{name}: a list")),
        }
    };
    let include = list("include")?;
    let exclude = list("exclude")?;
    let axes: Vec<&(String, Value)> = entries.iter().filter(|(k, _)| k != "include" && k != "exclude").collect();
    let mut out: Vec<Map<String, Value>> = if axes.is_empty() { vec![] } else { vec![Map::new()] };
    for (key, values) in &axes {
        let values = values.as_array().ok_or_else(|| format!("matrix.{key}: a list"))?;
        if out.len().saturating_mul(values.len()) > 4 * MOST_LEGS {
            return Err("the matrix is too large".into());
        }
        out = out
            .iter()
            .flat_map(|combination| {
                values.iter().map(move |v| {
                    let mut next = combination.clone();
                    next.insert(key.clone(), v.clone());
                    next
                })
            })
            .collect();
    }
    out.retain(|combination| !exclude.iter().any(|e| !e.is_empty() && e.iter().all(|(k, v)| combination.get(k) == Some(v))));
    let original = out.len();
    for extra in include {
        let mut taken = false;
        for combination in out.iter_mut().take(original) {
            let changes = extra.iter().any(|(k, v)| axes.iter().any(|(a, _)| a == k) && combination.get(k) != Some(v));
            if !changes {
                combination.extend(extra.clone());
                taken = true;
            }
        }
        if !taken {
            out.push(extra);
        }
    }
    if out.is_empty() {
        return Err("the matrix has no combination".into());
    }
    if out.len() > MOST_LEGS {
        return Err(format!("the matrix has more than {MOST_LEGS} combinations"));
    }
    Ok(out)
}

fn strategy(body: &yaml_serde::Mapping) -> Option<&yaml_serde::Mapping> {
    get(body, "strategy").and_then(Yaml::as_mapping)
}

impl Graph {
    pub fn parse(workflow: &[u8]) -> Result<Graph, String> {
        if workflow.len() > 1 << 20 {
            return Err("over 1 MB".into());
        }
        let doc: Yaml = yaml_serde::from_slice(workflow).map_err(|e| e.to_string())?;
        let jobs = doc.get("jobs").cloned().filter(Yaml::is_mapping).ok_or("no jobs")?;
        let graph = Graph { jobs, concurrency: doc.get("concurrency").cloned() };
        let nodes = graph.nodes()?;
        if nodes.len() > MOST_JOBS {
            return Err("too many jobs".into());
        }
        // no cycle: every job reaches its turn
        let mut done = BTreeSet::new();
        loop {
            let before = done.len();
            for n in &nodes {
                if n.needs.iter().all(|d| done.contains(d.as_str())) {
                    done.insert(n.id.as_str());
                }
            }
            if done.len() == nodes.len() {
                break;
            }
            if done.len() == before {
                return Err("jobs need each other in a circle".into());
            }
        }
        drop(nodes);
        Ok(graph)
    }

    fn nodes(&self) -> Result<Vec<Node<'_>>, String> {
        let map = self.jobs.as_mapping().ok_or("no jobs")?;
        let mut out = Vec::new();
        for (k, v) in map {
            let id = k.as_str().ok_or("job ids are strings")?.to_string();
            let body = v.as_mapping().ok_or_else(|| format!("job {id} is not a mapping"))?;
            let needs = match get(body, "needs") {
                None => vec![],
                Some(Yaml::String(s)) => vec![s.clone()],
                Some(Yaml::Sequence(items)) => items.iter().map(|i| i.as_str().map(str::to_string).ok_or("needs: job ids")).collect::<Result<_, _>>()?,
                Some(_) => return Err(format!("job {id}: needs")),
            };
            if let Some(unknown) = needs.iter().find(|n| !map.keys().any(|k| k.as_str() == Some(n))) {
                return Err(format!("job {id} needs unknown job {unknown}"));
            }
            out.push(Node { id, body, needs });
        }
        Ok(out)
    }

    /// The jobs in the order written
    pub fn shape(&self) -> Result<Vec<Shape>, String> {
        let shape = |n: Node| Shape {
            needs: n.needs.clone(),
            name: get(n.body, "name").and_then(scalar).unwrap_or_else(|| n.id.clone()),
            matrix: strategy(n.body).is_some_and(|s| get(s, "matrix").is_some()),
            id: n.id,
        };
        Ok(self.nodes()?.into_iter().map(shape).collect())
    }

    /// The names of a job's legs once its matrix is known; none before
    pub fn leg_names(&self, job: &str, progress: &Progress, base: &Contexts) -> Result<Vec<String>, String> {
        let nodes = self.nodes()?;
        let node = nodes.iter().find(|n| n.id == job).ok_or("no such job")?;
        let Some(JobState::Legs(legs)) = progress.jobs.get(job) else { return Ok(vec![]) };
        let c = self.contexts(base, self.needs_context(node, &nodes, progress), Status { success: true, ..Default::default() });
        legs.iter()
            .enumerate()
            .map(|(i, leg)| {
                let mut c = c.clone();
                c.set("matrix", Value::Object(leg.matrix.clone()));
                c.set("strategy", serde_json::json!({ "job-index": i, "job-total": legs.len() }));
                leg_name(node, &leg.matrix, &c)
            })
            .collect()
    }

    pub fn start(&self) -> Result<Progress, String> {
        Ok(Progress { jobs: self.nodes()?.into_iter().map(|n| (n.id, JobState::Waiting)).collect(), cancelled: false, stop_on_failure: false, failed: None })
    }

    /// Moves the run on: settles every job whose needs are done, and returns
    /// the legs that may start now (marked started). `base` holds the
    /// `github`, `inputs` and `vars` contexts.
    /// The workflow's own `concurrency:`, which the whole run holds
    pub fn concurrency(&self, base: &Contexts) -> Result<Option<Concurrency>, String> {
        self.concurrency.as_ref().map_or(Ok(None), |v| group_of(v, base))
    }

    pub fn advance(&self, progress: &mut Progress, base: &Contexts) -> Result<Vec<Ready>, String> {
        let nodes = self.nodes()?;
        let mut ready = Vec::new();
        loop {
            let mut moved = false;
            // the first job that counts and has failed, known before anything
            // else starts
            if progress.failed.is_none() {
                progress.failed = nodes
                    .iter()
                    .find(|n| {
                        !self.continues(n)
                            && match progress.jobs.get(&n.id) {
                                Some(JobState::Invalid(_)) => true,
                                Some(JobState::Legs(legs)) => legs.iter().any(|l| l.done == Some(Conclusion::Failure)),
                                _ => false,
                            }
                    })
                    .map(|n| n.id.clone());
                moved |= progress.failed.is_some();
            }
            for node in &nodes {
                if progress.jobs.get(&node.id) != Some(&JobState::Waiting) {
                    continue;
                }
                // after a stop only the jobs that say they run on a failure
                // start; the others never will, whatever they still wait for
                if progress.stops(&node.id) && !runs_after_a_stop(node) {
                    progress.jobs.insert(node.id.clone(), JobState::Stopped);
                    moved = true;
                    continue;
                }
                if !node.needs.iter().all(|n| progress.finished(n)) {
                    continue;
                }
                let state = self.expand(node, &nodes, progress, base);
                progress.jobs.insert(node.id.clone(), state.unwrap_or_else(JobState::Invalid));
                moved = true;
            }
            for node in &nodes {
                let fail_fast = strategy(node.body).and_then(|s| get(s, "fail-fast")).and_then(Yaml::as_bool).unwrap_or(true);
                let parallel = strategy(node.body)
                    .and_then(|s| get(s, "max-parallel"))
                    .and_then(Yaml::as_u64)
                    .map_or(MOST_LEGS, |n| n.clamp(1, MOST_LEGS as u64) as usize);
                let cancelled = (progress.cancelled || progress.stops(&node.id)) && !runs_after_a_stop(node);
                let continues = self.continues(node);
                let needs = self.needs_context(node, &nodes, progress);
                let Some(JobState::Legs(legs)) = progress.jobs.get_mut(&node.id) else { continue };
                let stop = cancelled
                    || (fail_fast && !continues && legs.iter().any(|l| l.done == Some(Conclusion::Failure)));
                let mut running = legs.iter().filter(|l| l.started && l.done.is_none()).count();
                let count = legs.len();
                for (i, leg) in legs.iter_mut().enumerate() {
                    if leg.started || leg.done.is_some() {
                        continue;
                    }
                    if stop {
                        leg.done = Some(Conclusion::Cancelled);
                        moved = true;
                        continue;
                    }
                    if running >= parallel {
                        break;
                    }
                    match self.ready(node, i, count, leg.matrix.clone(), needs.clone(), base) {
                        Ok(r) => {
                            leg.started = true;
                            running += 1;
                            ready.push(r);
                        }
                        Err(_) => {
                            leg.done = Some(Conclusion::Failure);
                            moved = true;
                        }
                    }
                }
            }
            if !moved {
                return Ok(ready);
            }
        }
    }

    /// The legs of a failed `fail-fast` job still running, to be cancelled
    pub fn to_cancel(&self, progress: &Progress) -> Result<Vec<(String, usize)>, String> {
        let mut out = Vec::new();
        for node in self.nodes()? {
            let Some(JobState::Legs(legs)) = progress.jobs.get(&node.id) else { continue };
            let fail_fast = strategy(node.body).and_then(|s| get(s, "fail-fast")).and_then(Yaml::as_bool).unwrap_or(true);
            let failed = fail_fast && !self.continues(&node) && legs.iter().any(|l| l.done == Some(Conclusion::Failure));
            if failed || ((progress.cancelled || progress.stops(&node.id)) && !runs_after_a_stop(&node)) {
                out.extend(legs.iter().enumerate().filter(|(_, l)| l.started && l.done.is_none()).map(|(i, _)| (node.id.clone(), i)));
            }
        }
        Ok(out)
    }

    /// Whether a failure of this job fails the run (not `continue-on-error`)
    pub fn counts(&self, job: &str) -> bool {
        self.nodes().ok().and_then(|n| n.into_iter().find(|n| n.id == job).map(|n| !self.continues(&n))).unwrap_or(true)
    }

    /// Whether another job `needs` this one, and so reads its outputs and
    /// downloads what it uploaded
    pub fn needed(&self, job: &str) -> bool {
        self.nodes().map_or(true, |n| n.iter().any(|n| n.needs.iter().any(|d| d == job)))
    }

    /// What running the job of the finished leg `leg` again takes: its id, and
    /// with it the jobs that need it and all that these need (their outputs
    /// and artifacts went with the run before). None: no job has such a leg
    pub fn again(&self, leg: &str) -> Result<Option<(String, BTreeSet<String>)>, String> {
        let nodes = self.nodes()?;
        let best = self.shape()?.into_iter().enumerate().filter_map(|(i, s)| Some((s.fits(leg)?, std::cmp::Reverse(i), s.id))).max();
        let Some((_, _, job)) = best else { return Ok(None) };
        let mut all = BTreeSet::from([job.clone()]);
        loop {
            let more: Vec<String> = nodes.iter().filter(|n| !all.contains(&n.id) && n.needs.iter().any(|d| all.contains(d))).map(|n| n.id.clone()).collect();
            if more.is_empty() {
                break;
            }
            all.extend(more);
        }
        loop {
            let more: Vec<String> = nodes.iter().filter(|n| all.contains(&n.id)).flat_map(|n| n.needs.clone()).filter(|d| !all.contains(d)).collect();
            if more.is_empty() {
                return Ok(Some((job, all)));
            }
            all.extend(more);
        }
    }

    fn continues(&self, node: &Node) -> bool {
        get(node.body, "continue-on-error").and_then(Yaml::as_bool).unwrap_or(false)
    }

    /// `needs.<job>` of a job's direct needs
    fn needs_context(&self, node: &Node, nodes: &[Node], progress: &Progress) -> Map<String, Value> {
        let mut out = Map::new();
        for name in &node.needs {
            let continues = nodes.iter().find(|n| &n.id == name).is_some_and(|n| self.continues(n));
            let mut outputs = Map::new();
            if let Some(JobState::Legs(legs)) = progress.jobs.get(name) {
                // each leg's non-empty values replace the ones before
                for leg in legs {
                    for (k, v) in &leg.outputs {
                        if !v.is_empty() || !outputs.contains_key(k) {
                            outputs.insert(k.clone(), Value::String(v.clone()));
                        }
                    }
                }
            }
            let mut result = progress.conclusion_of(name).unwrap_or(Conclusion::Failure);
            if continues && result == Conclusion::Failure {
                result = Conclusion::Success;
            }
            let mut entry = Map::new();
            entry.insert("result".into(), Value::String(result.word().into()));
            entry.insert("outputs".into(), Value::Object(outputs));
            out.insert(name.clone(), Value::Object(entry));
        }
        out
    }

    /// The status functions look at every job before this one
    fn status(&self, node: &Node, nodes: &[Node], progress: &Progress) -> Status {
        let mut before: BTreeSet<&str> = node.needs.iter().map(String::as_str).collect();
        let mut queue: Vec<&str> = before.iter().copied().collect();
        while let Some(id) = queue.pop() {
            for n in nodes.iter().filter(|n| n.id == id) {
                for d in &n.needs {
                    if before.insert(d) {
                        queue.push(d);
                    }
                }
            }
        }
        let results: Vec<Conclusion> = before
            .iter()
            .filter_map(|id| {
                let c = progress.conclusion_of(id)?;
                let continues = nodes.iter().find(|n| n.id == *id).is_some_and(|n| self.continues(n));
                Some(if continues && c == Conclusion::Failure { Conclusion::Success } else { c })
            })
            .collect();
        Status {
            success: results.iter().all(|c| *c == Conclusion::Success),
            failure: results.contains(&Conclusion::Failure),
            cancelled: progress.cancelled,
        }
    }

    fn contexts(&self, base: &Contexts, needs: Map<String, Value>, status: Status) -> Contexts {
        let mut c = base.clone();
        c.status = status;
        c.set("needs", Value::Object(needs));
        for name in ["inputs", "vars"] {
            c.roots.entry(name.to_string()).or_insert_with(|| Value::Object(Map::new()));
        }
        c
    }

    fn expand(&self, node: &Node, nodes: &[Node], progress: &Progress, base: &Contexts) -> Result<JobState, String> {
        let contexts = self.contexts(base, self.needs_context(node, nodes, progress), self.status(node, nodes, progress));
        let condition = match get(node.body, "if") {
            None => String::new(),
            Some(v) => scalar(v).ok_or("if: an expression")?,
        };
        if !expr::condition(&condition, &contexts).map_err(|e| format!("if: {e}"))? {
            return Ok(JobState::Skipped);
        }
        let combinations = match get(node.body, "strategy").and_then(Yaml::as_mapping).and_then(|s| get(s, "matrix")) {
            None => vec![Map::new()],
            Some(m) => legs(m, &contexts).map_err(|e| format!("matrix: {e}"))?,
        };
        Ok(JobState::Legs(
            combinations.into_iter().map(|matrix| Leg { matrix, started: false, done: None, outputs: BTreeMap::new() }).collect(),
        ))
    }

    fn ready(&self, node: &Node, leg: usize, legs: usize, matrix: Map<String, Value>, needs: Map<String, Value>, base: &Contexts) -> Result<Ready, String> {
        let mut c = self.contexts(base, needs.clone(), Status { success: true, ..Default::default() });
        c.set("matrix", Value::Object(matrix.clone()));
        c.set("strategy", serde_json::json!({ "job-index": leg, "job-total": legs }));
        let runs_on = match get(node.body, "runs-on") {
            None => vec![],
            Some(Yaml::Mapping(group)) => match get(group, "labels") {
                Some(l) => strings(json(l, &c, 0)?),
                None => vec![],
            },
            Some(v) => strings(json(v, &c, 0)?),
        };
        let timeout_minutes = match get(node.body, "timeout-minutes") {
            None => None,
            Some(v) => {
                let v = json(v, &c, 0)?;
                Some(v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).filter(|n| *n > 0).ok_or("timeout-minutes: a number of minutes")?)
            }
        };
        let environment = match get(node.body, "environment") {
            None => None,
            Some(Yaml::Mapping(e)) => get(e, "name").and_then(scalar),
            Some(v) => scalar(v),
        };
        let environment = environment.map(|e| expr::interpolate(&e, &c)).transpose()?.filter(|e| !e.is_empty());
        let name = leg_name(node, &matrix, &c)?;
        let concurrency = get(node.body, "concurrency").map(|v| group_of(v, &c)).transpose()?.flatten();
        let inputs = c.roots.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
        let called = if name == node.id { String::new() } else { name.clone() };
        Ok(Ready {
            job: node.id.clone(),
            leg,
            name,
            runs_on,
            environment,
            timeout_minutes,
            concurrency,
            resolved: Resolved { name: called, needs, matrix, inputs, artifacts: None },
        })
    }

    /// The job's result as the run shows it: failed only when a job that may
    /// not fail did
    pub fn conclusion(&self, progress: &Progress) -> Result<Option<Conclusion>, String> {
        let mut out = Conclusion::Success;
        for node in self.nodes()? {
            if !progress.finished(&node.id) {
                return Ok(None);
            }
            match progress.conclusion_of(&node.id) {
                Some(Conclusion::Failure) if !self.continues(&node) => out = Conclusion::Failure,
                Some(Conclusion::Cancelled) if out != Conclusion::Failure => out = Conclusion::Cancelled,
                _ => {}
            }
        }
        Ok(Some(out))
    }
}

/// A job whose `if:` asks to run whatever happened before it (clean-up,
/// reports): a stop at the first failure leaves it, and so does a cancel, as
/// on GitHub
fn runs_after_a_stop(node: &Node) -> bool {
    let condition = get(node.body, "if").and_then(scalar).unwrap_or_default();
    ["always()", "failure()", "cancelled()"].iter().any(|f| condition.contains(f))
}

/// What a run does with its other jobs once a job that counts has failed
/// (docs/design/ci.md, Failing at once)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnFailure {
    Finish,
    Stop,
}

/// A workflow's own choice: a comment `# commonty: on-failure=stop` (or
/// `finish`) above its first key. A comment, because GitHub refuses a
/// workflow with a key it does not know
pub fn on_failure_directive(workflow: &[u8]) -> Option<OnFailure> {
    String::from_utf8_lossy(workflow)
        .lines()
        .map(str::trim)
        .take_while(|l| l.is_empty() || l.starts_with('#') || *l == "---")
        .find_map(|l| match l.trim_start_matches('#').trim().strip_prefix("commonty:")?.trim() {
            "on-failure=stop" => Some(OnFailure::Stop),
            "on-failure=finish" => Some(OnFailure::Finish),
            _ => None,
        })
}

/// The workflow's own choice, else the repository's, else by the event: the
/// merge queue stops (its candidate is already refused), others finish
pub fn on_failure(workflow: &[u8], repository: Option<OnFailure>, event: &str) -> OnFailure {
    on_failure_directive(workflow).or(repository).unwrap_or(if event == "merge_group" { OnFailure::Stop } else { OnFailure::Finish })
}

fn strings(v: Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().map(expr::text).collect(),
        Value::Null => vec![],
        other => vec![expr::text(&other)],
    }
}

impl Progress {
    /// A job's result once every leg is done
    /// Whether a stop at the first failure reaches `job`. The failed job
    /// itself runs out (its clean-up steps), and within its matrix GitHub's
    /// `fail-fast` says what happens to the other legs
    pub fn stops(&self, job: &str) -> bool {
        self.stop_on_failure && self.failed.as_deref().is_some_and(|f| f != job)
    }

    /// Legs sent and not done
    pub fn running(&self) -> usize {
        self.jobs
            .values()
            .map(|j| match j {
                JobState::Legs(legs) => legs.iter().filter(|l| l.started && l.done.is_none()).count(),
                _ => 0,
            })
            .sum()
    }

    pub fn conclusion_of(&self, job: &str) -> Option<Conclusion> {
        match self.jobs.get(job)? {
            JobState::Waiting => None,
            JobState::Skipped => Some(Conclusion::Skipped),
            JobState::Stopped => Some(Conclusion::Cancelled),
            JobState::Invalid(_) => Some(Conclusion::Failure),
            JobState::Legs(legs) => {
                let all: Vec<Conclusion> = legs.iter().filter_map(|l| l.done).collect();
                if all.len() != legs.len() {
                    None
                } else if all.contains(&Conclusion::Failure) {
                    Some(Conclusion::Failure)
                } else if all.contains(&Conclusion::Cancelled) {
                    Some(Conclusion::Cancelled)
                } else if all.iter().all(|c| *c == Conclusion::Skipped) {
                    Some(Conclusion::Skipped)
                } else {
                    Some(Conclusion::Success)
                }
            }
        }
    }

    pub fn finished(&self, job: &str) -> bool {
        self.conclusion_of(job).is_some()
    }

    /// A started leg's result. Only the first counts: a box cannot change
    /// it, nor report a leg that was never sent.
    pub fn report(&mut self, job: &str, leg: usize, conclusion: Conclusion, outputs: BTreeMap<String, String>) -> Result<(), String> {
        let Some(JobState::Legs(legs)) = self.jobs.get_mut(job) else {
            return Err(format!("job {job} has no legs running"));
        };
        let leg = legs.get_mut(leg).ok_or("no such leg")?;
        if !leg.started || leg.done.is_some() {
            return Err(format!("job {job}: that leg is not running"));
        }
        if outputs.len() > 256 || outputs.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() > MOST_OUTPUT_BYTES {
            leg.done = Some(Conclusion::Failure);
            return Err(format!("job {job}: outputs over GitHub's 1 MB"));
        }
        leg.done = Some(conclusion);
        leg.outputs = outputs;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base(reference: &str) -> Contexts {
        let mut c = Contexts::default();
        c.set("github", json!({"ref": reference, "event_name": "push", "workflow": "w"}));
        c
    }

    fn run(yaml: &str) -> (Graph, Progress) {
        let g = Graph::parse(yaml.as_bytes()).unwrap();
        let p = g.start().unwrap();
        (g, p)
    }

    fn outputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn names(r: &[Ready]) -> Vec<String> {
        r.iter().map(|r| r.name.clone()).collect()
    }

    #[test]
    fn a_finished_leg_is_of_the_job_that_writes_its_name() {
        let g = Graph::parse(br#"
jobs:
  test: {strategy: {matrix: {os: [a, b]}}}
  "test (all)": {needs: test}
  build: {name: "Build ${{ matrix.os }} for ${{ matrix.cpu }}!", needs: [test], strategy: {matrix: {os: [a], cpu: [x]}}}
  plain: {name: Lint}
"#).unwrap();
        let shape = g.shape().unwrap();
        let of = |leg: &str| shape.iter().filter_map(|s| Some((s.fits(leg)?, s.id.as_str()))).max().map(|(_, id)| id);
        assert_eq!(of("test (a)"), Some("test"));
        assert_eq!(of("test (all)"), Some("test (all)"), "a job of that very name");
        assert_eq!(of("Build linux for arm64!"), Some("build"));
        assert_eq!(of("Build linux!"), None);
        assert_eq!(of("Lint"), Some("plain"));
        assert_eq!(of("Lint (a)"), None, "it has no matrix");
        assert_eq!(of("other"), None);
        assert_eq!(shape[2].needs, ["test"]);
    }

    #[test]
    fn a_jobs_legs_have_the_names_their_checks_have() {
        let (g, mut p) = run(W);
        let c = base("refs/heads/main");
        assert!(g.leg_names("test", &p, &c).unwrap().is_empty(), "its matrix is not known yet");
        g.advance(&mut p, &c).unwrap();
        p.report("changes", 0, Conclusion::Success, outputs(&[("app", "true")])).unwrap();
        let ready = g.advance(&mut p, &c).unwrap();
        let all = g.leg_names("test", &p, &c).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[..2], names(&ready)[..]);
    }

    const W: &str = r#"
jobs:
  changes:
    runs-on: ubuntu-24.04
    outputs: {app: '${{ steps.c.outputs.app }}'}
    steps: []
  test:
    needs: changes
    if: needs.changes.outputs.app == 'true'
    runs-on: ${{ matrix.os }}
    timeout-minutes: 45
    strategy:
      max-parallel: 2
      matrix:
        os: [a, b]
        n: [1, 2]
        exclude: [{os: b, n: 2}]
        include: [{os: a, extra: x}, {os: c}]
    steps: []
  gate:
    if: always()
    needs: [changes, test]
    runs-on: ubuntu-24.04
    steps: []
"#;

    #[test]
    fn what_a_failure_does_is_the_workflows_say_then_the_repositorys_then_the_events() {
        let plain = b"name: x\non: push\n";
        assert_eq!(on_failure(plain, None, "push"), OnFailure::Finish);
        assert_eq!(on_failure(plain, None, "pull_request"), OnFailure::Finish);
        assert_eq!(on_failure(plain, None, "merge_group"), OnFailure::Stop);
        assert_eq!(on_failure(plain, Some(OnFailure::Stop), "push"), OnFailure::Stop);
        let says = b"# CI\n# commonty: on-failure=finish\non: push\n";
        assert_eq!(on_failure(says, Some(OnFailure::Stop), "merge_group"), OnFailure::Finish);
        // only above the first key
        assert_eq!(on_failure_directive(b"on: push\n# commonty: on-failure=stop\n"), None);
    }

    #[test]
    fn needs_if_matrix_and_max_parallel() {
        let (g, mut p) = run(W);
        let base = base("refs/heads/main");
        let first = g.advance(&mut p, &base).unwrap();
        assert_eq!(names(&first), ["changes"]);
        assert!(g.advance(&mut p, &base).unwrap().is_empty());
        p.report("changes", 0, Conclusion::Success, outputs(&[("app", "true")])).unwrap();
        let two = g.advance(&mut p, &base).unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(two[0].runs_on, ["a"]);
        assert_eq!(two[0].timeout_minutes, Some(45));
        assert_eq!(Value::Object(two[0].resolved.matrix.clone()), json!({"os": "a", "n": 1, "extra": "x"}));
        assert_eq!(two[0].resolved.needs["changes"]["outputs"]["app"], "true");
        let Some(JobState::Legs(legs)) = p.jobs.get("test") else { panic!() };
        let all: Vec<Value> = legs.iter().map(|l| Value::Object(l.matrix.clone())).collect();
        assert_eq!(all, vec![json!({"os":"a","n":1,"extra":"x"}), json!({"os":"a","n":2,"extra":"x"}), json!({"os":"b","n":1}), json!({"os":"c"})]);
        for i in 0..2 {
            p.report("test", i, Conclusion::Success, BTreeMap::new()).unwrap();
        }
        assert_eq!(g.advance(&mut p, &base).unwrap().len(), 2);
        for i in 2..4 {
            p.report("test", i, Conclusion::Success, BTreeMap::new()).unwrap();
        }
        let gate = g.advance(&mut p, &base).unwrap();
        assert_eq!(names(&gate), ["gate"]);
        assert_eq!(gate[0].resolved.needs["test"]["result"], "success");
        p.report("gate", 0, Conclusion::Success, BTreeMap::new()).unwrap();
        assert_eq!(g.conclusion(&p).unwrap(), Some(Conclusion::Success));
    }

    #[test]
    fn a_skipped_need_skips_what_follows_unless_it_asks_otherwise() {
        let (g, mut p) = run(W);
        let base = base("refs/heads/x");
        g.advance(&mut p, &base).unwrap();
        p.report("changes", 0, Conclusion::Success, outputs(&[("app", "false")])).unwrap();
        let next = g.advance(&mut p, &base).unwrap();
        assert_eq!(names(&next), ["gate"]);
        assert_eq!(p.jobs["test"], JobState::Skipped);
        assert_eq!(next[0].resolved.needs["test"]["result"], "skipped");
    }

    #[test]
    fn fail_fast_cancels_the_rest_and_a_failure_fails_the_run() {
        let (g, mut p) = run(W);
        let base = base("refs/heads/main");
        g.advance(&mut p, &base).unwrap();
        p.report("changes", 0, Conclusion::Success, outputs(&[("app", "true")])).unwrap();
        g.advance(&mut p, &base).unwrap();
        p.report("test", 0, Conclusion::Failure, BTreeMap::new()).unwrap();
        assert_eq!(g.to_cancel(&p).unwrap(), vec![("test".to_string(), 1)]);
        // nothing more of the matrix starts; the gate waits for the one running
        assert!(g.advance(&mut p, &base).unwrap().is_empty());
        p.report("test", 1, Conclusion::Cancelled, BTreeMap::new()).unwrap();
        assert_eq!(names(&g.advance(&mut p, &base).unwrap()), ["gate"]);
        p.report("gate", 0, Conclusion::Success, BTreeMap::new()).unwrap();
        assert_eq!(g.conclusion(&p).unwrap(), Some(Conclusion::Failure));
    }

    #[test]
    fn a_matrix_from_a_jobs_output() {
        let (g, mut p) = run(r#"
jobs:
  list: {runs-on: x, steps: []}
  vm:
    needs: list
    runs-on: x
    strategy: {fail-fast: false, matrix: {check: '${{ fromJSON(needs.list.outputs.checks) }}'}}
    steps: []
  bundle:
    needs: list
    runs-on: ${{ matrix.os }}
    strategy: {matrix: {include: '${{ fromJSON(needs.list.outputs.bundles) }}'}}
    steps: []
  whole:
    needs: list
    runs-on: x
    strategy: {matrix: '${{ fromJSON(needs.list.outputs.matrix) }}'}
    steps: []
"#);
        let base = base("refs/heads/main");
        g.advance(&mut p, &base).unwrap();
        p.report("list", 0, Conclusion::Success, outputs(&[
            ("checks", r#"["ci-vm","ci-egress"]"#),
            ("bundles", r#"[{"os":"ubuntu-24.04","platform":"linux"}]"#),
            ("matrix", r#"{"n":[1,2]}"#),
        ])).unwrap();
        let ready = g.advance(&mut p, &base).unwrap();
        assert_eq!(names(&ready), ["vm (ci-vm)", "vm (ci-egress)", "bundle (ubuntu-24.04, linux)", "whole (1)", "whole (2)"]);
        p.report("vm", 0, Conclusion::Failure, BTreeMap::new()).unwrap();
        assert!(g.to_cancel(&p).unwrap().is_empty());
    }

    #[test]
    fn what_cannot_be_worked_out_fails_that_job() {
        let (g, mut p) = run("jobs:\n  a: {runs-on: x, strategy: {matrix: {n: '${{ fromJSON(needs.no.outputs.x) }}'}}}\n");
        assert!(g.advance(&mut p, &base("r")).unwrap().is_empty());
        assert!(matches!(&p.jobs["a"], JobState::Invalid(e) if e.contains("fromJSON")));
        assert_eq!(g.conclusion(&p).unwrap(), Some(Conclusion::Failure));
        assert!(Graph::parse(b"jobs: {a: {needs: b}, b: {needs: a}}").is_err());
        assert!(Graph::parse(b"jobs: {a: {needs: c}}").is_err());
    }

    // a box reports only the leg it was sent, once
    #[test]
    fn a_report_counts_once_and_only_for_a_started_leg() {
        let (g, mut p) = run(W);
        assert!(p.report("changes", 0, Conclusion::Success, BTreeMap::new()).is_err());
        g.advance(&mut p, &base("r")).unwrap();
        p.report("changes", 0, Conclusion::Failure, BTreeMap::new()).unwrap();
        assert!(p.report("changes", 0, Conclusion::Success, BTreeMap::new()).is_err());
        assert!(p.report("changes", 1, Conclusion::Success, BTreeMap::new()).is_err());
        assert!(p.report("gate", 0, Conclusion::Success, BTreeMap::new()).is_err());
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Progress>(&text).unwrap(), p);
    }
}

// The page of one workflow's run for a commit (docs/design/ci.md, The run
// page): its jobs as a graph, each leg's state, record and earlier attempts,
// a leg's log step by step, and stopping it or running it again. While the
// run goes on here, its state is the one the jobs are queued from (runs.rs);
// else it is worked out from the workflow at the commit and the records, so
// every device shows the same.

use crate::app::Local;
use crate::dispatch::Queue;
use crate::record::RunRecord;
use crate::storage::Storage;
use commonty_ci_workflow::graph::{Graph, Shape};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::BufRead;

fn hex40(s: &str) -> Result<(), String> {
    (s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then_some(()).ok_or_else(|| "not a commit id".into())
}

/// The workflow file at the commit, where this device has it
fn source(c: &mut dyn Storage, local: &Local, repo: &str, commit: &str, workflow: &str) -> Result<Option<Vec<u8>>, String> {
    let bare = local.bare(repo);
    if !crate::gitcli::Git::at(&bare).has(commit) {
        local.fill(c, repo)?;
    }
    let git = crate::gitcli::Git::at(&bare);
    if !git.has(commit) {
        // a fork's, or a branch gone since: its records still show
        return Ok(None);
    }
    let blob = git.cmd().args(["cat-file", "blob", &format!("{commit}:{workflow}")]).output().map_err(|e| e.to_string())?;
    Ok((blob.status.success() && blob.stdout.len() <= 1 << 20).then_some(blob.stdout))
}

fn record(r: &RunRecord) -> Value {
    json!({
        "run": r.run, "conclusion": r.conclusion, "started": r.started, "finished": r.finished,
        "outputs": r.outputs.iter().map(|o| json!({
            "name": o.name, "size": o.size,
            "kind": if o.kind == crate::record::OutputKind::Log { "log" } else { "artifact" },
        })).collect::<Vec<_>>(),
    })
}

/// A leg as its records say it: the newest is its own, unless `apart` (it is
/// not over yet), when all of them are earlier attempts
fn leg(name: &str, state: &str, mut records: Vec<&RunRecord>, apart: bool) -> Value {
    records.sort_by_key(|r| std::cmp::Reverse((r.started, r.finished)));
    let mut all = records.into_iter().map(record);
    let own = if apart { None } else { all.next() };
    json!({ "name": name, "state": state, "record": own, "earlier": all.collect::<Vec<_>>() })
}

pub fn page(c: &mut dyn Storage, local: &Local, repo: &str, commit: &str, workflow: &str) -> Result<Value, String> {
    hex40(commit)?;
    let all = crate::ci::runs(c, repo)?;
    let records: Vec<&RunRecord> = all.values().filter(|r| !r.deleted && r.commit == commit && r.workflow == workflow).collect();
    let queue = Queue::at(&local.dir);
    let (mut v, by) = match queue.runs().going(repo, commit, workflow, &queue)? {
        Some(mut going) => {
            let by = std::mem::take(&mut going.by);
            (live(going, &records, workflow), Some(by))
        }
        None => {
            let text = source(c, local, repo, commit, workflow)?;
            if records.is_empty() && text.is_none() {
                return Err("no such run".into());
            }
            (finished(text.as_deref(), &records, workflow), crate::starts::list(c, repo).remove(&(commit.into(), workflow.into())))
        }
    };
    v["by"] = json!(by);
    v["message"] = json!(crate::starts::messages(&local.bare(repo), &[commit.to_string()].into()).remove(commit));
    Ok(v)
}

/// Whether it can be run again from the commit alone: by a push or a pull
/// request. What a person or the clock started had inputs or a time of its own
fn starts_again(source: &[u8], workflow: &str) -> bool {
    commonty_ci_workflow::workflow::parse(workflow, source).is_ok_and(|w| w.on.iter().any(|on| on.event == "push" || on.event.starts_with("pull_request")))
}

fn title(source: &[u8], workflow: &str) -> String {
    let file = workflow.rsplit('/').next().unwrap_or(workflow);
    commonty_ci_workflow::workflow::parse(workflow, source).ok().map(|w| w.name).filter(|n| !n.trim().is_empty() && n != workflow).unwrap_or_else(|| file.into())
}

fn live(going: crate::runs::Going, records: &[&RunRecord], workflow: &str) -> Value {
    let shape = Graph::parse(going.source.as_bytes()).and_then(|g| g.shape()).unwrap_or_default();
    let needs: BTreeMap<&str, &Vec<String>> = shape.iter().map(|s| (s.id.as_str(), &s.needs)).collect();
    // one job run again: the others stand as their records say
    let before = if going.part { finished(Some(going.source.as_bytes()), records, workflow) } else { Value::Null };
    let stood = |id: &str| before["jobs"].as_array().into_iter().flatten().find(|j| j["id"] == id);
    let jobs: Vec<Value> = going
        .jobs
        .iter()
        .map(|j| {
            if let Some(as_it_was) = stood(&j.id).filter(|_| j.state == "skipped") {
                return as_it_was.clone();
            }
            let legs: Vec<Value> = j
                .legs
                .iter()
                .map(|l| {
                    let was = stood(&j.id).and_then(|b| b["legs"].as_array()?.iter().find(|b| b["name"] == l.name));
                    if let Some(as_it_was) = was.filter(|_| l.state == "skipped") {
                        return as_it_was.clone();
                    }
                    let over = !matches!(l.state, "waiting" | "queued" | "running");
                    let its: Vec<&RunRecord> = records.iter().filter(|r| r.job == l.name).copied().collect();
                    // over with no record of its own: counted as passed by an
                    // earlier attempt, or never sent
                    let own = its.iter().any(|r| r.started >= going.began);
                    let mut v = leg(&l.name, l.state, its, !(over && (own || l.state == "success")));
                    v["job"] = json!(l.job);
                    v
                })
                .collect();
            json!({ "id": j.id, "needs": needs.get(j.id.as_str()), "state": j.state, "why": j.why, "legs": legs })
        })
        .collect();
    let state = if going.cancelled { "stopping" } else if going.failed { "failing" } else { "running" };
    json!({ "workflow": workflow, "name": title(going.source.as_bytes(), workflow), "going": true, "began": going.began, "state": state, "jobs": jobs })
}

fn finished(source: Option<&[u8]>, records: &[&RunRecord], workflow: &str) -> Value {
    let graph = source.and_then(|s| Graph::parse(s).ok());
    let shape: Vec<Shape> = graph.as_ref().and_then(|g| g.shape().ok()).unwrap_or_default();
    let mut of: BTreeMap<Option<usize>, BTreeMap<&str, Vec<&RunRecord>>> = BTreeMap::new();
    for r in records {
        let best = shape.iter().enumerate().filter_map(|(i, s)| Some((s.fits(&r.job)?, std::cmp::Reverse(i)))).max().map(|(_, i)| i.0);
        of.entry(best).or_default().entry(r.job.as_str()).or_default().push(r);
    }
    let legs = |by: Option<&BTreeMap<&str, Vec<&RunRecord>>>| -> (Vec<Value>, Vec<String>) {
        let mut out: Vec<Value> = by.into_iter().flatten().map(|(name, rs)| {
            let mut v = leg(name, "", rs.clone(), false);
            v["state"] = v["record"]["conclusion"].clone();
            v
        }).collect();
        out.sort_by_key(|v| natural(v["name"].as_str().unwrap_or("")));
        let states = out.iter().filter_map(|v| v["state"].as_str().map(String::from)).collect();
        (out, states)
    };
    let mut worst = "success";
    let mut count = |states: &[String], counts: bool| {
        for s in states {
            match s.as_str() {
                "failure" if counts => worst = "failure",
                "cancelled" | "stopped" if worst != "failure" => worst = "cancelled",
                "unknown" if worst == "success" => worst = "unknown",
                _ => {}
            }
        }
    };
    let mut jobs = Vec::new();
    for (i, s) in shape.iter().enumerate() {
        let (legs, states) = legs(of.get(&Some(i)));
        count(&states, graph.as_ref().is_none_or(|g| g.counts(&s.id)));
        let state = if legs.is_empty() { "notRun" } else { "legs" };
        jobs.push(json!({ "id": s.id, "needs": s.needs, "state": state, "why": null, "legs": legs }));
    }
    // of a job the file does not have, or with no file here
    for (name, rs) in of.get(&None).into_iter().flatten() {
        let one = BTreeMap::from([(*name, rs.clone())]);
        let (legs, states) = legs(Some(&one));
        count(&states, true);
        jobs.push(json!({ "id": name, "needs": [], "state": "legs", "why": null, "legs": legs }));
    }
    let state = if records.is_empty() { "notRun" } else { worst };
    let again = source.is_some_and(|s| starts_again(s, workflow));
    json!({ "workflow": workflow, "name": title(source.unwrap_or_default(), workflow), "going": false, "again": again, "state": state, "jobs": jobs })
}

/// `test (2)` before `test (10)`
fn natural(s: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let words = rest[digits..].bytes().take_while(|b| !b.is_ascii_digit()).count();
        out.push((rest[..digits].parse().unwrap_or(0), rest[digits..digits + words].to_string()));
        rest = &rest[digits + words..];
    }
    out
}

/// The most of one step's output shown, and of a log's in all: the end of it,
/// where a failure is. The whole log can be saved
const MOST_STEP: usize = 1 << 20;
const MOST_STEPS: usize = 8 << 20;
// one event of the engine, a step's whole output in it
const MOST_LINE: u64 = 256 << 20;

#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Step {
    pub name: String,
    /// "success", "failure", "skipped"; none for what no step printed
    pub conclusion: Option<String>,
    pub ms: u64,
    pub text: String,
    /// its start is left out
    pub cut: bool,
}

/// A log without what only a terminal reads: colours, and a line written over
/// again and again shows as it was last
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let line = &line[line.rfind('\r').map_or(0, |i| i + 1)..];
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\u{1b}' => match chars.next() {
                    Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                    // a title or a link: to its end mark
                    Some(']') => while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    },
                    _ => {}
                },
                '\t' => out.push(ch),
                c if c.is_control() => {}
                c => out.push(c),
            }
        }
        out.push('\n');
    }
    out
}

/// What a step printed, from the engine's report of it: its command first,
/// then its output, then what it said beside it
fn printed(event: &Value) -> String {
    let output = event["output"].as_str().unwrap_or("");
    let command = event["command"].as_str().map(|c| c.trim_end().lines().map(|l| format!("$ {l}\n")).collect::<String>()).unwrap_or_default();
    let (said, ran) = match output.split_once("Standard Output:\n") {
        Some((before, said)) => (said, before.starts_with("Exit code:")),
        None => match output.split_once("Standard Error:\n") {
            Some((before, said)) => (said, before.starts_with("Exit code:")),
            None if output.starts_with("Exit code:") => ("", true),
            None => (output, false),
        },
    };
    let mut out = if ran || !command.is_empty() { command } else { String::new() };
    for line in plain(&said.replacen("\nStandard Error:\n", "\n", 1)).lines() {
        if line.trim_start().starts_with("::endgroup::") {
            continue;
        }
        let line = line.trim_start().strip_prefix("::group::").unwrap_or(line);
        out.push_str(line);
        out.push('\n');
    }
    if let Some(code) = event["exit_code"].as_i64().filter(|c| *c != 0) {
        out.push_str(&format!("Exit code {code}\n"));
    }
    out
}

fn tail(text: String, most: usize) -> (String, bool) {
    if text.len() <= most {
        return (text, false);
    }
    let from = text.len() - most;
    let at = text.as_bytes()[from..].iter().position(|b| *b == b'\n').map_or(text.len(), |n| from + n + 1);
    (text[at..].to_string(), true)
}

/// A stored log as its steps
pub fn read_steps(mut log: impl BufRead) -> Result<Vec<Step>, String> {
    let mut out: Vec<Step> = Vec::new();
    let mut rest = String::new();
    loop {
        let mut line = Vec::new();
        use std::io::Read;
        let n = (&mut log).take(MOST_LINE).read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let Some(event) = serde_json::from_slice::<Value>(&line).ok().filter(|e| e["type"].is_string()) else {
            // the engine's own words, or a log that is not of steps
            rest.push_str(&plain(&String::from_utf8_lossy(&line)));
            rest = tail(rest, MOST_STEP).0;
            continue;
        };
        if event["type"] != "step_finished" {
            continue;
        }
        let name = event["step"].as_str().unwrap_or("").to_string();
        let conclusion = event["conclusion"].as_str().map(String::from);
        // the steps a guest adds around the workflow's own (executor's engine.rs)
        if name.starts_with("Commonty: ") && conclusion.as_deref() != Some("failure") {
            continue;
        }
        let (text, cut) = tail(printed(&event), MOST_STEP);
        out.push(Step { name, conclusion, ms: event["duration_ms"].as_u64().unwrap_or(0), text, cut });
    }
    if !rest.trim().is_empty() {
        out.push(Step { name: String::new(), conclusion: None, ms: 0, text: rest, cut: false });
    }
    // too much in all: a failed step's is kept whole, the others share the rest
    let total: usize = out.iter().map(|s| s.text.len()).sum();
    if total > MOST_STEPS {
        let share = MOST_STEPS / 2 / out.len();
        for s in out.iter_mut().filter(|s| s.conclusion.as_deref() != Some("failure")) {
            let (text, cut) = tail(std::mem::take(&mut s.text), share);
            s.text = text;
            s.cut |= cut;
        }
    }
    Ok(out)
}

pub fn steps(c: &mut dyn Storage, local: &Local, repo: &str, run: &str) -> Result<Value, String> {
    // each read has a file of its own: two logs may be opened at once
    static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nth = READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::fs::create_dir_all(&local.dir).map_err(|e| e.to_string())?;
    let dest = local.dir.join(format!("steps-{}-{nth}.tmp", std::process::id()));
    let steps = crate::ci::read(c, repo, run, "log", &dest)
        .and_then(|_| read_steps(std::io::BufReader::new(std::fs::File::open(&dest).map_err(|e| e.to_string())?)));
    let _ = std::fs::remove_file(&dest);
    serde_json::to_value(steps?).map_err(|e| e.to_string())
}

/// Stops the runs of a workflow for a commit. The jobs that had not left are
/// over, each with a record that says so; a box that has one is told by the
/// sender's next round (app/git, ci.rs)
pub fn stop(c: &mut dyn Storage, local: &Local, repo: &str, commit: &str, workflow: &str) -> Result<Value, String> {
    let queue = Queue::at(&local.dir);
    let now = crate::repo::now();
    let over = queue.runs().cancel(repo, commit, workflow, &queue, now)?;
    let fresh = crate::repo::Fresh::sync(c, 0);
    for spec in &over {
        let run = crate::ci::Run {
            run: spec.job[..32].to_string(),
            commit: spec.commit.clone(),
            workflow: spec.workflow.clone(),
            job: spec.name.clone().unwrap_or_else(|| spec.job_name.clone()),
            conclusion: "cancelled".into(),
            started: now,
            finished: now,
        };
        // the run is stopped, whether or not that can be written down
        if let Err(e) = crate::ci::store(c, repo, run, &[], &[], &fresh).and_then(|_| crate::starts::keep(c, repo, spec, &fresh)) {
            eprintln!("git: {repo}: a stopped job was not written down: {e}");
        }
    }
    Ok(json!({ "stopped": over.len() }))
}

pub fn again(c: &mut dyn Storage, local: &Local, repo: &str, commit: &str, workflow: &str, all: bool, job: Option<&str>) -> Result<Value, String> {
    hex40(commit)?;
    if let Some(leg) = job {
        let text = source(c, local, repo, commit, workflow)?.ok_or("the workflow is not here")?;
        Graph::parse(&text)?.again(leg)?.ok_or("no such job in this workflow")?;
    }
    // one job is run whatever became of it
    let did = crate::queue::again(c, local, repo, commit, all || job.is_some(), Some(crate::queue::Only { workflow, job }))?;
    if did["queued"] == 0 && did["pulls"].as_array().is_none_or(|p| p.is_empty()) {
        return Err(if all { "no push or pull request starts this workflow: use Run a workflow" } else { "nothing of it is left to run" }.into());
    }
    Ok(did)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(run: &str, job: &str, conclusion: &str, started: u64) -> RunRecord {
        RunRecord {
            owner: [0; 32], repo: "tool".into(), run: run.into(), seq: 1, commit: "c".into(), workflow: "w.yml".into(), job: job.into(),
            conclusion: conclusion.into(), started, finished: started + 60, deleted: false, outputs: vec![], signer: [0; 32], sig: [0; 64],
        }
    }

    const W: &[u8] = br#"
name: Tests
on: push
jobs:
  build: {runs-on: a, steps: []}
  test: {needs: build, strategy: {matrix: {n: [2, 10]}}, runs-on: a, steps: []}
  lint: {continue-on-error: true, runs-on: a, steps: []}
  deploy: {needs: [test, lint], runs-on: a, steps: []}
"#;

    #[test]
    fn a_finished_run_is_drawn_from_its_file_and_records() {
        let all = [
            rec("a", "build", "success", 1),
            rec("b", "test (10)", "success", 2),
            rec("c", "test (2)", "failure", 2),
            rec("d", "test (2)", "success", 9),
            rec("e", "lint", "failure", 3),
        ];
        let v = finished(Some(W), &all.iter().collect::<Vec<_>>(), ".commonty/workflows/w.yml");
        assert_eq!((v["name"].as_str(), v["state"].as_str(), v["going"].as_bool()), (Some("Tests"), Some("success"), Some(false)), "a job that may fail fails nothing");
        assert_eq!(v["again"], true);
        assert!(!starts_again(b"on: {workflow_dispatch: {}, schedule: [{cron: '0 3 * * *'}]}\njobs: {a: {runs-on: a, steps: []}}\n", "w.yml"));
        let jobs = v["jobs"].as_array().unwrap();
        assert_eq!(jobs.iter().map(|j| j["id"].as_str().unwrap()).collect::<Vec<_>>(), ["build", "test", "lint", "deploy"]);
        let legs = jobs[1]["legs"].as_array().unwrap();
        assert_eq!(legs.iter().map(|l| l["name"].as_str().unwrap()).collect::<Vec<_>>(), ["test (2)", "test (10)"]);
        assert_eq!((legs[0]["record"]["run"].as_str(), legs[0]["state"].as_str()), (Some("d"), Some("success")), "the newest attempt");
        assert_eq!(legs[0]["earlier"][0]["run"], "c");
        assert_eq!((jobs[3]["state"].as_str(), &jobs[3]["needs"]), (Some("notRun"), &json!(["test", "lint"])));
        // the file is not here: its records still show
        let v = finished(None, &[&all[2]], ".commonty/workflows/w.yml");
        assert_eq!(v["again"], false, "nothing to run it from");
        assert_eq!((v["name"].as_str(), v["state"].as_str(), v["jobs"][0]["id"].as_str()), (Some("w.yml"), Some("failure"), Some("test (2)")));
    }

    #[test]
    fn a_log_reads_as_its_steps() {
        let event = |v: Value| format!("{v}\n");
        let log = [
            event(json!({ "type": "job_started", "job": "a" })),
            event(json!({ "type": "step_finished", "step": "Build", "conclusion": "success", "duration_ms": 1200, "exit_code": 0, "command": "make\nmake install",
                "output": "Exit code: 0\nCommand: make\n\nStandard Output:\n::group::Compile\n\u{1b}[32mok\u{1b}[0m\n::endgroup::\n1%\r50%\r100%\r\n\nStandard Error:\nwarned\n" })),
            event(json!({ "type": "step_finished", "step": "Commonty: report outputs", "conclusion": "success", "output": "x" })),
            event(json!({ "type": "step_finished", "step": "Test", "conclusion": "failure", "duration_ms": 5, "exit_code": 2, "command": "make test",
                "output": "Exit code: 2\nCommand: make test\n\nStandard Error:\nbroke\n" })),
            event(json!({ "type": "step_finished", "step": "actions/checkout@v4", "conclusion": "success", "output": "Checked out" })),
            "the engine's own word\n".into(),
        ].concat();
        let got = read_steps(log.as_bytes()).unwrap();
        assert_eq!(got.iter().map(|s| (s.name.as_str(), s.conclusion.as_deref(), s.ms)).collect::<Vec<_>>(),
            [("Build", Some("success"), 1200), ("Test", Some("failure"), 5), ("actions/checkout@v4", Some("success"), 0), ("", None, 0)]);
        assert_eq!(got[0].text, "$ make\n$ make install\nCompile\nok\n100%\n\nwarned\n");
        assert_eq!(got[1].text, "$ make test\nbroke\nExit code 2\n");
        assert_eq!(got[2].text, "Checked out\n");
        assert_eq!(got[3].text, "the engine's own word\n");
        // a job that never ran says why, and is no step
        assert_eq!(read_steps(&b"stopped, because lint failed\n"[..]).unwrap()[0].text, "stopped, because lint failed\n");
    }

    #[test]
    fn a_long_step_shows_its_end() {
        let line = "0123456789\n";
        let long = json!({ "type": "step_finished", "step": "Long", "conclusion": "failure", "output": line.repeat(MOST_STEP / line.len() + 100) });
        let got = read_steps(long.to_string().as_bytes()).unwrap();
        assert!(got[0].cut && got[0].text.len() <= MOST_STEP && got[0].text.starts_with(line) && got[0].text.ends_with(line));
        let many: String = (0..20).map(|i| {
            let mut e = long.clone();
            e["conclusion"] = json!(if i == 7 { "failure" } else { "success" });
            format!("{e}\n")
        }).collect();
        let got = read_steps(many.as_bytes()).unwrap();
        assert!(got[7].text.len() > MOST_STEP - 20, "the failed one whole");
        assert!(got.iter().map(|s| s.text.len()).sum::<usize>() <= MOST_STEPS);
    }
}

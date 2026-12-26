//! A stand-in for a box that runs CI, for the developer pages (docs.rs). What
//! starts a workflow, its jobs' order, matrix, conditions, values and secrets,
//! and where a run is kept are the app's own code; only the engine and the
//! job's machine are made up: each `run:` step is a bash of this computer, in
//! a checkout of the job's commit. A step with `uses:` is refused: a push
//! would have to fetch the action first, and nothing here leaves this computer.
use commonty_ci_workflow::expr::{condition, interpolate, Contexts, Status};
use commonty_ci_workflow::graph::Conclusion;
use commonty_ci_workflow::{report, resolve};
use commonty_git::ci::{store, File, Run};
use commonty_git::dispatch::{JobSpec, Queue};
use commonty_git::record::OutputKind;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use yaml_serde::Value as Yaml;

static LAST: Mutex<u64> = Mutex::new(0);

/// The queue of the device at `storage` run until it is empty
pub fn drain(storage: &Path, username: &str) {
    let queue = Queue::at(&storage.join("agent-git"));
    loop {
        let mut jobs = queue.list();
        jobs.sort_by(|a, b| (&a.workflow, &a.job_name, &a.name).cmp(&(&b.workflow, &b.job_name, &b.name)));
        if jobs.is_empty() {
            return;
        }
        for spec in jobs {
            // stopped or cancelled by one before it
            if !queue.list().iter().any(|s| s.job == spec.job) {
                continue;
            }
            queue.take(&spec.job).unwrap();
            // a second of its own, so that newest first has one answer
            let now = commonty_git::repo::now();
            let at = {
                let mut last = LAST.lock().unwrap();
                *last = now.max(*last + 1);
                *last
            };
            let ran = run(storage, username, &spec);
            keep(storage, &spec, at, if ran.passed { "success" } else { "failure" }, &ran.log, Some(&ran.artifacts), &ran.secrets);
            let conclusion = if ran.passed { Conclusion::Success } else { Conclusion::Failure };
            let moved = queue.runs().report(&spec, conclusion, ran.outputs, &queue, at).unwrap();
            for job in moved.cancel {
                if let Some(s) = queue.list().into_iter().find(|s| s.job == job) {
                    queue.take(&job).unwrap();
                    queue.runs().report(&s, Conclusion::Cancelled, BTreeMap::new(), &queue, at).unwrap();
                }
            }
            for s in moved.stopped {
                let because = moved.because.clone().unwrap_or_default();
                keep(storage, &s, at, "stopped", &format!("stopped, because {because} failed\n"), None, &[]);
            }
        }
    }
}

struct Ran {
    passed: bool,
    log: String,
    artifacts: Vec<u8>,
    outputs: BTreeMap<String, String>,
    secrets: Vec<String>,
}

// `name=value` lines, and `name<<END` to a line that is END
fn assignments(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        if let Some((name, end)) = l.split_once("<<").filter(|(n, _)| !n.contains('=')) {
            let value: Vec<&str> = lines.by_ref().take_while(|l| *l != end).collect();
            out.push((name.into(), value.join("\n")));
        } else if let Some((name, value)) = l.split_once('=') {
            out.push((name.into(), value.into()));
        }
    }
    out
}

fn variables(of: &Yaml, c: &Contexts) -> Vec<(String, String)> {
    let Some(m) = of.get("env").and_then(Yaml::as_mapping) else { return vec![] };
    m.iter().map(|(k, v)| (k.as_str().unwrap().to_string(), interpolate(&plain(v), c).unwrap())).collect()
}

fn plain(v: &Yaml) -> String {
    v.as_str().map_or_else(|| yaml_serde::to_string(v).unwrap().trim().to_string(), str::to_string)
}

fn run(storage: &Path, username: &str, spec: &JobSpec) -> Ran {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    let bare = commonty_git::app::Local::new(&storage.join("agent-git"), username).bare(&spec.repo);
    let git = |args: &[&str]| {
        let o = Command::new("git").args(args).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    git(&["clone", "-q", bare.to_str().unwrap(), work.to_str().unwrap()]);
    git(&["-C", work.to_str().unwrap(), "checkout", "-q", "--detach", &spec.commit]);
    let source = std::fs::read(work.join(&spec.workflow)).unwrap();

    let names = commonty_ci_workflow::secrets::referenced(&source, &spec.job_name).unwrap();
    let git_ref = spec.context.github["ref"].as_str().unwrap_or_default();
    let mut c = commonty_git_testing::open(storage).unwrap();
    let given = commonty_git::secrets::for_job(&mut c, &spec.repo, &names, git_ref, &spec.workflow, spec.fork, spec.environment.as_deref()).unwrap();
    let secrets: BTreeMap<String, String> = given.into_iter().map(|g| (g.name, g.value.to_string())).collect();

    let mut doc: Yaml = yaml_serde::from_slice(&source).unwrap();
    let names: Vec<&str> = secrets.keys().map(String::as_str).collect();
    resolve::job_document(&mut doc, &spec.job_name, spec.resolved.as_ref(), &names).unwrap();
    let job = doc["jobs"][spec.job_name.as_str()].clone();

    let mut c = Contexts { status: Status { success: true, ..Status::default() }, ..Contexts::default() };
    c.set("github", spec.context.github.clone());
    c.set("inputs", spec.context.github["event"].get("inputs").cloned().unwrap_or(json!({})));
    c.set("runner", json!({ "os": "Linux", "arch": "X64" }));
    c.set("matrix", spec.resolved.as_ref().map(|r| Value::Object(r.matrix.clone())).unwrap_or(json!({})));
    c.set("secrets", json!(secrets));
    let mut env = variables(&doc, &c);
    env.extend(variables(&job, &c));
    let mut done = Map::new();
    let (mut log, mut summary) = (String::new(), String::new());
    let mut passed = true;
    for step in job["steps"].as_sequence().unwrap() {
        c.set("steps", Value::Object(done.clone()));
        c.set("env", json!(env.iter().cloned().collect::<BTreeMap<_, _>>()));
        c.status = Status { success: passed, failure: !passed, cancelled: false };
        if !condition(step.get("if").map(plain).unwrap_or_default().as_str(), &c).unwrap() {
            continue;
        }
        let text = step.get("run").and_then(Yaml::as_str).unwrap_or_else(|| panic!("{}: a step this test cannot run: {step:?}", spec.workflow));
        let text = interpolate(text, &c).unwrap();
        let file = |n: &str| {
            let p = tmp.path().join(n);
            std::fs::write(&p, "").unwrap();
            p
        };
        let (outputs, envs, page) = (file("output"), file("env"), file("summary"));
        let o = Command::new("bash")
            .args(["-eo", "pipefail", "-c", &format!("exec 2>&1\n{text}")])
            .current_dir(&work)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", tmp.path())
            .env("CI", "true")
            .envs(&spec.context.env)
            .envs(env.clone())
            .envs(variables(step, &c))
            .env("GITHUB_OUTPUT", &outputs)
            .env("GITHUB_ENV", &envs)
            .env("GITHUB_STEP_SUMMARY", &page)
            .output()
            .unwrap();
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        let ok = o.status.success();
        let forgiven = step.get("continue-on-error").and_then(Yaml::as_bool).unwrap_or(false);
        let word = |ok: bool| if ok { "success" } else { "failure" };
        // as the engine writes a step's end (report.rs, annotations_of_log)
        let event = json!({
            "type": "step_finished",
            "name": step.get("name").map(plain).unwrap_or_else(|| text.lines().next().unwrap_or("").into()),
            "conclusion": word(ok || forgiven),
            "output": format!("Exit code: {}\nCommand: {text}\n\nStandard Output:\n{}", o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout)),
        });
        log.push_str(&format!("{event}\n"));
        summary.push_str(&read(&page));
        if let Some(id) = step.get("id").and_then(Yaml::as_str) {
            let outputs: BTreeMap<_, _> = assignments(&read(&outputs)).into_iter().collect();
            done.insert(id.into(), json!({ "outputs": outputs, "outcome": word(ok), "conclusion": word(ok || forgiven) }));
        }
        env.extend(assignments(&read(&envs)));
        passed &= ok || forgiven;
    }
    c.set("steps", Value::Object(done));
    let outputs: BTreeMap<String, String> =
        job.get("outputs").and_then(Yaml::as_mapping).into_iter().flatten().map(|(k, v)| (k.as_str().unwrap().into(), interpolate(&plain(v), &c).unwrap())).collect();
    // the job's artifacts, holding its report, as the guest's last step leaves them
    let folder = tmp.path().join("artifacts").join(report::FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(report::FILE), json!({ "outputs": outputs, "summary": summary }).to_string()).unwrap();
    let artifacts = Command::new("tar").arg("-C").arg(tmp.path().join("artifacts")).args(["-c", "."]).output().unwrap().stdout;
    Ran { passed, log, outputs, artifacts, secrets: secrets.into_values().collect() }
}

fn keep(storage: &Path, spec: &JobSpec, at: u64, conclusion: &str, log: &str, artifacts: Option<&[u8]>, secrets: &[String]) {
    let tmp = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    let mut add = |name: &str, kind, bytes: &[u8]| {
        let path = tmp.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        files.push(File { name: name.into(), kind, path });
    };
    add("log", OutputKind::Log, log.as_bytes());
    if let Some(tar) = artifacts {
        add("artifacts.tar", OutputKind::Artifact, tar);
        if let Some(page) = commonty_git::runs::summary(log.as_bytes(), tar) {
            add("summary.md", OutputKind::Artifact, page.as_bytes());
        }
    }
    let run = Run {
        run: spec.job[..32].into(),
        commit: spec.commit.clone(),
        workflow: spec.workflow.clone(),
        job: spec.name.clone().unwrap_or_else(|| spec.job_name.clone()),
        conclusion: conclusion.into(),
        started: at,
        finished: at,
    };
    let mut c = commonty_git_testing::open(storage).unwrap();
    let fresh = commonty_git::repo::Fresh::sync(&mut c, 0);
    store(&mut c, &spec.repo, run, &files, secrets, &fresh).unwrap();
}

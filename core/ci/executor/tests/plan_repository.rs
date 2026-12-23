// Every Linux, Windows and Android job of this repository's own workflows,
// worked out as the dispatcher does (the job graph), reduced as the guest
// does, and planned by the pinned engine itself: each must be accepted as it
// is written. Needs the engine and the repository, so it is run by
// tests/ci/plan-repository.sh (docs/design/ci.md, Jobs that depend on jobs).
use commonty_ci_client::Input;
use commonty_ci_executor::engine;
use commonty_ci_workflow::{
    expr::Contexts,
    graph::{Conclusion, Graph, Ready},
    resolve,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::PathBuf, process::Command};

fn input(job: &str) -> Input {
    serde_json::from_value(json!({
        "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
        "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
        "workflow_digest": "d".repeat(64), "job_name": job,
        "engine_revision": commonty_ci_client::ENGINE_REV,
        "target": {"os": "Linux", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
        "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
        "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
        "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main", "secrets": []
    }))
    .unwrap()
}

/// What the deciding jobs would say when everything has to run
fn outputs_of(name: &str) -> String {
    match name {
        "bundles" => r#"[{"os":"ubuntu-24.04","platform":"linux-x86_64"},{"os":"windows-latest","platform":"windows-x86_64"}]"#.into(),
        // the walk's machines, as .github/walk-shards.py prints them
        "walk_shards" => r#"[{"shard":1,"sections":"settings,org,mail,files","agent":true},{"shard":2,"sections":"git,pages","agent":false}]"#.into(),
        "checks" | "early" | "candidates" => r#"["ci-vm","storage"]"#.into(),
        "rest" => r#"[{"check":"ci-vm","drv":"/nix/store/x.drv"}]"#.into(),
        "skipped" | "drvs" => "{}".into(),
        "platform_os" => r#"["windows-latest","macos-latest"]"#.into(),
        "windows" => r#"["ci-vm-windows"]"#.into(),
        "units" | "app_units" => "commonty-app-core commonty-app".into(),
        "sections" => String::new(),
        "tree" => "f".repeat(40),
        n if n.ends_with("proven") => "false".into(),
        _ => "true".into(),
    }
}

fn declared_outputs(workflow: &[u8], job: &str) -> BTreeMap<String, String> {
    let doc: yaml_serde::Value = yaml_serde::from_slice(workflow).unwrap();
    doc["jobs"][job]
        .get("outputs")
        .and_then(yaml_serde::Value::as_mapping)
        .map(|m| m.keys().map(|k| k.as_str().unwrap().to_string()).map(|k| (k.clone(), outputs_of(&k))).collect())
        .unwrap_or_default()
}

fn plan(engine: &str, repository: &std::path::Path, workflow: &[u8], ready: &Ready, event: &str) -> Result<(), String> {
    let mut document: yaml_serde::Value = yaml_serde::from_slice(workflow).map_err(|e| e.to_string())?;
    engine::check_actions(&document)?;
    resolve::job_document(&mut document, &ready.job, Some(&ready.resolved), &[])?;
    let derived = repository.join(".github/workflows/commonty-derived.yml");
    fs::write(&derived, yaml_serde::to_string(&document).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let out = Command::new(engine)
        .current_dir(repository)
        .env("HOME", repository)
        .env("WRKFLW_EVERY_MATRIX_LEG", "1")
        .args(["--format", "json", "plan", "--runtime", "emulation", "--job", &ready.job, "--event", event, "--branch", "main"])
        .arg(&derived)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("the engine: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let mut plan: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    // this test runs on Linux; a Windows leg runs in a Windows guest, where
    // the engine substitutes nothing
    if ready.runs_on.iter().any(|l| l.starts_with("windows")) {
        plan["unverified"] = json!([]);
    }
    let mut input = input(&ready.job);
    input.event = event.into();
    engine::check_plan(&plan, &input).map_err(|e| format!("{e}\n{plan:#}"))
}

#[test]
#[ignore = "needs the engine (COMMONTY_CI_ENGINE): tests/ci/plan-repository.sh"]
fn every_job_of_this_repository_plans() {
    let engine = std::env::var("COMMONTY_CI_ENGINE").expect("COMMONTY_CI_ENGINE: the pinned engine");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
    // a checkout, as the guest has
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "--allow-empty", "-m", "t"],
    ] {
        assert!(Command::new("git").arg("-C").arg(dir.path()).args(args).status().unwrap().success());
    }
    let mut failures = Vec::new();
    let mut planned = 0;
    let mut workflows: Vec<_> = fs::read_dir(root.join(".github/workflows")).unwrap().map(|e| e.unwrap().path()).collect();
    workflows.sort();
    // release.yml signs with what only GitHub gives it
    for path in workflows.iter().filter(|p| !p.ends_with("release.yml")) {
        let bytes = fs::read(path).unwrap();
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let graph = Graph::parse(&bytes).unwrap();
        // a push to main, and the merge queue's dispatch
        for (event, reference, inputs) in [
            ("push", "refs/heads/main", json!({})),
            ("workflow_dispatch", "refs/heads/queue/1", json!({"base": "c".repeat(40), "check": "ci-vm", "rev": "c".repeat(40)})),
        ] {
            let parsed = commonty_ci_workflow::workflow::parse(&format!(".github/workflows/{file}"), &bytes).unwrap();
            if parsed.trigger(event).is_none() {
                continue;
            }
            let mut context = Contexts::default();
            context.set("github", json!({
                "ref": reference, "ref_name": reference.rsplit('/').next(), "event_name": event, "sha": "c".repeat(40),
                "workflow": file.trim_end_matches(".yml"), "event": {"before": "b".repeat(40)},
            }));
            context.set("inputs", inputs);
            let mut progress = graph.start().unwrap();
            loop {
                let ready = graph.advance(&mut progress, &context).unwrap();
                if ready.is_empty() {
                    break;
                }
                for r in ready {
                    // Macs are the exclusion (David, 2026-12-22)
                    if !r.runs_on.iter().any(|l| l.starts_with("macos")) {
                        match plan(&engine, dir.path(), &bytes, &r, event) {
                            Ok(()) => planned += 1,
                            Err(e) => failures.push(format!("{file} {} on {event}: {e}", r.name)),
                        }
                    }
                    progress.report(&r.job, r.leg, Conclusion::Success, declared_outputs(&bytes, &r.job)).unwrap();
                }
            }
            for (job, state) in &progress.jobs {
                if let commonty_ci_workflow::graph::JobState::Invalid(why) = state {
                    failures.push(format!("{file} {job} on {event}: {why}"));
                }
                if !progress.finished(job) {
                    failures.push(format!("{file} {job} on {event}: never ran"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(planned > 40, "only {planned} legs planned");
    println!("{planned} job legs planned");
}

#[test]
fn earlier_artifacts_are_uploaded_again_before_the_jobs_steps() {
    let tmp = tempfile::TempDir::new().unwrap();
    for name in ["bundle", "it's $(x)", ".hidden"] {
        std::fs::create_dir_all(tmp.path().join("commonty-inherited").join(name)).unwrap();
    }
    let mut document: yaml_serde::Value = yaml_serde::from_str("jobs: {a: {steps: [{run: mine}]}}").unwrap();
    let names = commonty_ci_executor::engine::inherit_steps(&mut document, "a", tmp.path()).unwrap();
    // a name a shell would read as more than a name is not carried
    assert_eq!(names, ["bundle"]);
    let steps = document["jobs"]["a"]["steps"].as_sequence().unwrap();
    assert_eq!(steps.len(), 4);
    assert_eq!(steps[1]["with"]["path"].as_str(), Some("commonty-inherited/bundle"));
    assert_eq!(steps[3]["run"].as_str(), Some("mine"));
}

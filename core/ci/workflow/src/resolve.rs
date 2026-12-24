// The workflow one job VM runs: only the job it was given, its one matrix
// leg, and what the engine cannot know (`needs`, `inputs`, `vars`, the secrets
// the job was not given) filled in. The signed workflow is not changed; the
// guest derives this from it (docs/design/ci.md, Jobs that depend on jobs).

use crate::expr::{self, Contexts, Known, Status};
use crate::graph::Resolved;
use serde_json::{Map, Value};
use yaml_serde::Value as Yaml;

fn key(k: &str) -> Yaml {
    Yaml::String(k.into())
}

fn walk(v: &mut Yaml, k: Known, c: &Contexts, depth: usize) -> Result<(), String> {
    if depth > 64 {
        return Err("workflow nested too deeply".into());
    }
    match v {
        Yaml::String(s) if s.contains("${{") => *s = expr::fill(s, k, c)?,
        Yaml::Sequence(items) => {
            for item in items {
                walk(item, k, c, depth + 1)?;
            }
        }
        Yaml::Mapping(m) => {
            for (name, value) in m.iter_mut() {
                // an `if:` is an expression with or without `${{ }}`
                match value {
                    Yaml::String(s) if name.as_str() == Some("if") => *s = expr::fill_condition(s, k, c)?,
                    _ => walk(value, k, c, depth + 1)?,
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Derives the job's own workflow in place. `given_secrets` are the names the
/// job was given.
/// `github.token` and `secrets.GITHUB_TOKEN` as the secret the box is given:
/// the engine would ask GitHub for them
pub fn use_job_token(document: &mut Yaml) {
    fn named(text: &str) -> String {
        let to = format!("secrets.{}", crate::secrets::JOB_TOKEN);
        text.replace("secrets.GITHUB_TOKEN", &to).replace("github.token", &to)
    }
    // `bare`: an `if:`, which is an expression without its braces
    fn walk(value: &mut Yaml, bare: bool) {
        match value {
            Yaml::String(s) if bare || s.contains("${{") => *s = named(s),
            Yaml::Sequence(all) => all.iter_mut().for_each(|v| walk(v, false)),
            Yaml::Mapping(map) => map.iter_mut().for_each(|(k, v)| walk(v, k.as_str() == Some("if"))),
            _ => {}
        }
    }
    walk(document, false);
}

pub fn job_document(document: &mut Yaml, job: &str, resolved: Option<&Resolved>, given_secrets: &[&str]) -> Result<(), String> {
    // a job that waits on others, or has a matrix, is only run as the device
    // worked it out: never with those quietly left out
    let asked = document.get("jobs").and_then(|j| j.get(job)).ok_or("the assigned job is not in the workflow")?;
    if resolved.is_none() && (asked.get("needs").is_some() || asked.get("strategy").and_then(|s| s.get("matrix")).is_some()) {
        return Err("the job needs other jobs or a matrix, and its input resolves neither".into());
    }
    let resolved = &resolved.cloned().unwrap_or_default();
    let mut contexts = Contexts { status: Status { success: true, ..Status::default() }, ..Contexts::default() };
    contexts.set("needs", Value::Object(resolved.needs.clone()));
    contexts.set("inputs", Value::Object(resolved.inputs.clone()));
    contexts.set("vars", Value::Object(Map::new()));
    contexts.set("secrets", Value::Object(Map::new()));
    let known = Known { roots: &["needs", "inputs", "vars"], given_secrets };

    let root = document.as_mapping_mut().ok_or("workflow is not a mapping")?;
    // the device schedules; the guest runs one job now
    root.remove(key("concurrency"));
    root.remove(key("run-name"));
    if let Some(env) = root.get_mut(key("env")) {
        walk(env, known, &contexts, 0)?;
    }
    let jobs = root.get_mut(key("jobs")).and_then(Yaml::as_mapping_mut).ok_or("no jobs")?;
    let mut body = jobs.get(key(job)).cloned().ok_or("the assigned job is not in the workflow")?;
    let body_map = body.as_mapping_mut().ok_or("the job is not a mapping")?;
    // decided by the device before the job was sent
    for decided in ["needs", "if", "concurrency"] {
        body_map.remove(key(decided));
    }
    body_map.remove(key("strategy"));
    walk(&mut body, known, &contexts, 0)?;
    if !resolved.matrix.is_empty() {
        let leg: Yaml = yaml_serde::to_value(serde_json::json!({ "matrix": { "include": [resolved.matrix] } })).map_err(|e| e.to_string())?;
        body.as_mapping_mut().ok_or("the job is not a mapping")?.insert(key("strategy"), leg);
    }
    let mut only = yaml_serde::Mapping::new();
    only.insert(key(job), body);
    root.insert(key("jobs"), Yaml::Mapping(only));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jobs_token_is_named_wherever_the_workflow_reads_it() {
        let mut doc: Yaml = yaml_serde::from_str(
            "env: {A: '${{ github.token }}'}\njobs:\n  j:\n    if: secrets.GITHUB_TOKEN != ''\n    steps: [{run: 'echo github.token', env: {T: 'x ${{ secrets.GITHUB_TOKEN }}'}}]\n",
        )
        .unwrap();
        use_job_token(&mut doc);
        assert_eq!(doc["env"]["A"].as_str(), Some("${{ secrets.COMMONTY_JOB_TOKEN }}"));
        assert_eq!(doc["jobs"]["j"]["if"].as_str(), Some("secrets.COMMONTY_JOB_TOKEN != ''"));
        assert_eq!(doc["jobs"]["j"]["steps"][0]["env"]["T"].as_str(), Some("x ${{ secrets.COMMONTY_JOB_TOKEN }}"));
        // text that is no expression is left as written
        assert_eq!(doc["jobs"]["j"]["steps"][0]["run"].as_str(), Some("echo github.token"));
    }
    use serde_json::json;

    #[test]
    fn one_job_one_leg_with_needs_filled_in() {
        let mut doc: Yaml = yaml_serde::from_str(
            r#"
on: push
concurrency: {group: x}
env: {TOKEN: '${{ secrets.NOT_GIVEN }}', KEPT: '${{ secrets.GIVEN }}'}
jobs:
  changes: {runs-on: x, steps: []}
  test:
    needs: changes
    if: needs.changes.outputs.app == 'true'
    runs-on: ${{ matrix.os }}
    strategy: {fail-fast: false, matrix: {os: [a, b]}}
    env:
      UNITS: ${{ needs.changes.outputs.units }}
      BASE: ${{ github.event_name == 'workflow_dispatch' && inputs.base || '' }}
    steps:
      - if: needs.changes.outputs.app == 'true' && runner.os == 'Linux'
        run: echo ${{ matrix.os }} ${{ needs.changes.result }} ${{ github.sha }} ${{ hashFiles('x') }}
"#,
        )
        .unwrap();
        let resolved = Resolved {
            name: String::new(),
            needs: json!({"changes": {"result": "success", "outputs": {"app": "true", "units": "a b"}}}).as_object().unwrap().clone(),
            matrix: json!({"os": "b"}).as_object().unwrap().clone(),
            inputs: json!({"base": "abc"}).as_object().unwrap().clone(),
            artifacts: None,
        };
        job_document(&mut doc, "test", Some(&resolved), &["GIVEN"]).unwrap();
        assert!(doc.get("concurrency").is_none());
        assert_eq!(doc["env"]["TOKEN"], key(""));
        assert_eq!(doc["env"]["KEPT"], key("${{ secrets.GIVEN }}"));
        assert_eq!(doc["jobs"].as_mapping().unwrap().len(), 1);
        let job = &doc["jobs"]["test"];
        assert!(job.get("needs").is_none() && job.get("if").is_none());
        assert_eq!(job["env"]["UNITS"], key("a b"));
        assert_eq!(job["env"]["BASE"], key("${{ (((github['event_name'] == 'workflow_dispatch') && 'abc') || '') }}"));
        assert_eq!(job["steps"][0]["if"], key("(true && (runner['os'] == 'Linux'))"));
        assert_eq!(job["steps"][0]["run"], key("echo ${{ matrix.os }} success ${{ github.sha }} ${{ hashFiles('x') }}"));
        assert_eq!(job["strategy"]["matrix"]["include"][0]["os"], key("b"));
        assert!(job_document(&mut doc, "other", Some(&resolved), &[]).is_err());
        let mut needs: Yaml = yaml_serde::from_str("jobs: {a: {needs: b}, c: {strategy: {matrix: {n: [1]}}}, d: {steps: []}}").unwrap();
        for job in ["a", "c"] {
            assert!(job_document(&mut needs.clone(), job, None, &[]).is_err());
        }
        job_document(&mut needs, "d", None, &[]).unwrap();
    }
}

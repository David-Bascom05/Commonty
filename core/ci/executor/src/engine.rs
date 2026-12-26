//! Guest-only bridge to the pinned upstream engine. Never call this from the
//! host placement agent. An unsupported engine feature is an explicit failure,
//! not a successful check against another OS or an unexecuted action.
use commonty_ci_client::{digest, Input, Os, Verdict, MAX_MANIFEST};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Installed guest tools, not workflow-supplied executable paths.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tools {
    pub engine: PathBuf,
    pub git: PathBuf,
    pub path: String,
    pub exporter: PathBuf,
    pub artifacts: PathBuf,
    /// the image's own variables for the steps (its tools' homes), written
    /// by the image's build (windows-full/run.ps1's Seal); none on Linux
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// variables naming a home of the job's own (`<root>/homes/<name>`),
    /// seeded from the image's where one is given (guest::seed_home): the
    /// image's own stays read-only to the job
    #[serde(default)]
    pub homes: BTreeMap<String, Option<PathBuf>>,
}

/// Engine plans are inspected before running. This rejects upstream's silent
/// platform substitutions and protects the one-job-per-VM resource boundary.
pub fn check_plan(plan: &Value, input: &Input) -> Result<(), String> {
    if plan["type"] != "plan" || plan["kind"] != "github" || plan["would_run"] != true {
        return Err("workflow did not produce an executable GitHub job plan".into());
    }
    let jobs = plan["jobs"].as_array().ok_or("engine omitted jobs")?;
    if jobs.len() != 1 || jobs[0]["id"].as_str() != Some(&input.job_name) {
        return Err("guest plan must contain exactly the assigned job; dependencies require resolved input context".into());
    }
    if !plan["unverified"]
        .as_array()
        .ok_or("engine omitted platform evidence")?
        .is_empty()
    {
        return Err("engine would substitute another operating system".into());
    }
    let matrix = &jobs[0]["matrix"];
    if !matrix.is_null()
        && (matrix["dynamic"] == true
            || matrix["combinations"]
                .as_array()
                .is_none_or(|a| a.len() != 1))
    {
        return Err("guest plan must contain one resolved matrix leg".into());
    }
    if !plan["missing_secrets"]
        .as_array()
        .ok_or("engine omitted secret requirements")?
        .is_empty()
    {
        return Err("workflow requires unavailable protected material".into());
    }
    Ok(())
}

fn actual_os() -> Os {
    if cfg!(target_os = "windows") {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::MacOs
    } else {
        Os::Linux
    }
}

/// Reject mutable remote action refs before the engine can resolve them. The
/// owner-side action importer rewrites approved pins to local content paths.
pub fn check_actions(document: &yaml_serde::Value) -> Result<(), String> {
    match document {
        yaml_serde::Value::Mapping(map) => {
            for (key, value) in map {
                if key.as_str() == Some("uses") {
                    let uses = value.as_str().ok_or("action reference must be a string")?;
                    if let Some(local) = uses.strip_prefix("./") {
                        if !commonty_ci_client::relative_path(local) {
                            return Err("invalid local action path".into());
                        }
                    } else if let Some((image, hash)) = uses
                        .strip_prefix("docker://")
                        .and_then(|s| s.split_once("@sha256:"))
                    {
                        if image.is_empty() || !commonty_control_worker::protocol::reference(hash) {
                            return Err("container action must be digest pinned".into());
                        }
                    } else if let Some((repository, revision)) = uses.rsplit_once('@') {
                        if repository.starts_with("github.com/")
                            || repository.split('/').count() < 2
                            || revision.len() != 40
                            || !revision.bytes().all(|b| b.is_ascii_hexdigit())
                        {
                            return Err("remote action must be explicitly imported or pinned to an exact commit".into());
                        }
                    } else {
                        return Err("remote actions must first be imported and visibly pinned in the signed action lock".into());
                    }
                }
                check_actions(value)?;
            }
        }
        yaml_serde::Value::Sequence(values) => {
            for value in values {
                check_actions(value)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The event, ref and filter facts the engine needs, from the signed input.
/// Commonty already decided the workflow runs for this event (the trigger
/// rules in commonty_ci_workflow); the engine's own filter gets the same facts.
pub fn event_args(input: &Input) -> Vec<String> {
    let mut args = vec!["--event".to_string(), input.event.clone()];
    let Some(c) = &input.context else {
        args.extend(["--branch".into(), input.branch.clone()]);
        return args;
    };
    match &c.tag {
        Some(tag) => args.extend(["--tag".into(), tag.clone()]),
        None => args.extend(["--branch".into(), input.branch.clone()]),
    }
    if let Some(base) = &c.base_branch {
        args.extend(["--base-branch".into(), base.clone()]);
    }
    if let Some(activity) = &c.activity {
        args.extend(["--activity-type".into(), activity.clone()]);
    }
    match &c.changed {
        Some(files) if !files.is_empty() => args.extend(["--changed-files".into(), files.join(",")]),
        _ => args.push("--no-strict-filter".into()),
    }
    args
}

/// Adds the inert event values to the derived workflow's top-level `env:`.
pub fn event_env(executable: &mut yaml_serde::Value, input: &Input) -> Result<(), String> {
    // github.event.* : the engine's expressions read it from GITHUB_EVENT_*
    // names in its env context, which only the workflow's `env:` feeds (a
    // wall: upstream takes no event file). Only inert values go there; the
    // rest are in the process environment alone. A workflow's own env never
    // replaces the engine's reserved names, and these are all GITHUB_EVENT_
    // (Context::valid).
    if let Some(context) = &input.context {
        let root = executable
            .as_mapping_mut()
            .ok_or("workflow is not a mapping")?;
        let key = yaml_serde::Value::String("env".into());
        if !root.get(&key).is_some_and(yaml_serde::Value::is_mapping) {
            root.insert(key.clone(), yaml_serde::Value::Mapping(Default::default()));
        }
        let env = root
            .get_mut(&key)
            .and_then(yaml_serde::Value::as_mapping_mut)
            .ok_or("workflow env")?;
        for (name, value) in context.env.iter().filter(|(_, v)| inert(v)) {
            let name = yaml_serde::Value::String(name.clone());
            if !env.contains_key(&name) {
                env.insert(name, yaml_serde::Value::String(value.clone()));
            }
        }
    }
    Ok(())
}

/// The job's last step: its `outputs:` and step summary, read by the engine
/// as the steps left them, written where the artifacts are (the engine
/// reports neither). Output names go as data; only the job's own output
/// expressions are evaluated.
/// The run's earlier artifacts, uploaded again before the job's own steps. The
/// engine's workspace starts empty and it uploads from nowhere else, so they
/// are copied into it, uploaded, and removed.
pub fn inherit_steps(executable: &mut yaml_serde::Value, job: &str, workspace: &Path) -> Result<Vec<String>, String> {
    let folder = workspace.join(crate::guest::INHERITED);
    let Ok(entries) = fs::read_dir(&folder) else { return Ok(vec![]) };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        // they reach a shell and `with:`: only what needs no quoting there,
        // and nothing the engine would evaluate
        .filter(|n| !n.starts_with('.') && n.chars().all(|c| c.is_alphanumeric() || " ._-+()=,@".contains(c)))
        .collect();
    names.sort();
    if names.is_empty() {
        return Ok(names);
    }
    let from = folder
        .to_str()
        .ok_or("guest workspace path encoding")?
        .replace('\\', "/")
        .replace('\'', "'\"'\"'");
    let here = crate::guest::INHERITED;
    let shell = |name: &str, run: String| serde_json::json!({ "name": name, "shell": "bash", "run": run });
    let mut added = vec![shell("Commonty: bring the run's artifacts", format!("mkdir {here} && cp -R '{from}/.' {here}/"))];
    added.extend(names.iter().map(|name| {
        serde_json::json!({
            "name": format!("Commonty: the run's artifact {name}"),
            "uses": format!("actions/upload-artifact@commonty-engine-{}", commonty_ci_client::ENGINE_REV),
            "with": {"name": name, "path": format!("{here}/{name}"), "include-hidden-files": true},
        })
    }));
    added.push(shell("Commonty: clear them away", format!("rm -rf {here}")));
    let steps = executable
        .get_mut("jobs")
        .and_then(|j| j.get_mut(job))
        .and_then(|j| j.get_mut("steps"))
        .and_then(yaml_serde::Value::as_sequence_mut)
        .ok_or("the job has no steps")?;
    for (i, step) in added.into_iter().enumerate() {
        steps.insert(i, yaml_serde::to_value(step).map_err(|e| e.to_string())?);
    }
    Ok(names)
}

pub fn report_step(executable: &mut yaml_serde::Value, job: &str, helper: &str) -> Result<(), String> {
    let job = executable
        .get_mut("jobs")
        .and_then(|j| j.get_mut(job))
        .and_then(yaml_serde::Value::as_mapping_mut)
        .ok_or("the job is not a mapping")?;
    let mut env = serde_json::Map::new();
    let mut names = Vec::new();
    if let Some(outputs) = job.get("outputs").and_then(yaml_serde::Value::as_mapping) {
        for (i, (name, value)) in outputs.iter().enumerate() {
            let name = name.as_str().filter(|n| inert(n)).ok_or("output names are plain strings")?;
            let value = value.as_str().ok_or("an output is a string")?;
            env.insert(format!("COMMONTY_OUTPUT_{i}"), value.into());
            names.push(name.to_string());
        }
    }
    env.insert("COMMONTY_OUTPUT_NAMES".into(), serde_json::to_string(&names).map_err(|e| e.to_string())?.into());
    let step = yaml_serde::to_value(serde_json::json!({
        "name": "Commonty: report outputs", "if": "${{ always() }}", "shell": "bash",
        "env": env,
        "run": format!("'{helper}' collect-report"),
    }))
    .map_err(|e| e.to_string())?;
    job.get_mut("steps")
        .and_then(yaml_serde::Value::as_sequence_mut)
        .ok_or("the job has no steps")?
        .push(step);
    Ok(())
}

pub const OIDC_TOKEN: &str = "ACTIONS_ID_TOKEN_REQUEST_TOKEN";
pub const OIDC_URL: &str = "https://oidc.commonty.org/token?v=1";

/// A job given an OIDC grant (as the material ACTIONS_ID_TOKEN_REQUEST_TOKEN)
/// gets GitHub's two variables in its own `env:`, so actions asking for a
/// token find them (the engine keeps credential-named host variables from
/// remote actions, and knows nothing of id-token; a wall). The value is our
/// own expression over the secret, never event data.
pub fn oidc_env(
    executable: &mut yaml_serde::Value,
    job: &str,
    secrets: &BTreeMap<String, String>,
) -> Result<(), String> {
    if !secrets.contains_key(OIDC_TOKEN) {
        return Ok(());
    }
    let job = executable
        .get_mut("jobs")
        .and_then(|j| j.get_mut(job))
        .and_then(yaml_serde::Value::as_mapping_mut)
        .ok_or("the job is not a mapping")?;
    let key = yaml_serde::Value::String("env".into());
    if !job.get(&key).is_some_and(yaml_serde::Value::is_mapping) {
        job.insert(key.clone(), yaml_serde::Value::Mapping(Default::default()));
    }
    let env = job.get_mut(&key).and_then(yaml_serde::Value::as_mapping_mut).ok_or("job env")?;
    env.insert("ACTIONS_ID_TOKEN_REQUEST_URL".into(), OIDC_URL.into());
    env.insert(OIDC_TOKEN.into(), format!("${{{{ secrets.{OIDC_TOKEN} }}}}").into());
    Ok(())
}

/// Git's config for the engine (its HOME is the job's .ci-home): one
/// `url.<copy>.insteadOf <github>` per pinned action. Every value comes from
/// the signed input's lock, made of checked names and commits.
pub fn write_git_config(workspace: &Path, redirects: &[(String, String)]) -> Result<(), String> {
    let home = workspace.join(".ci-home");
    // the checkout's own `.ci-home` is never a link to somewhere else
    if crate::runas::reparse_point(&home) {
        return Err("the job's home is a symlink or reparse point".into());
    }
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let mut text = String::new();
    for (key, value) in redirects {
        let (url, _) = key
            .strip_prefix("url.")
            .and_then(|k| k.rsplit_once('.'))
            .ok_or("bad redirect")?;
        if [url, value.as_str()].iter().any(|s| s.contains(['"', '\\', '\n', '\r', ']'])) {
            return Err("bad redirect".into());
        }
        text.push_str(&format!("[url \"{url}\"]\n\tinsteadOf = {value}\n"));
    }
    fs::write(home.join(".gitconfig"), text).map_err(|e| e.to_string())
}

/// An event value that cannot start or end an expression: only these go
/// into the evaluated workflow `env:`. The engine evaluates `${{ }}` in a
/// workflow's env values once, so a branch name or pull request title
/// holding `${{ secrets.X }}` would otherwise run as an expression.
pub fn inert(value: &str) -> bool {
    !value.contains("${{") && !value.contains("}}")
}

fn base(
    tools: &Tools,
    workspace: &Path,
    secrets: &BTreeMap<String, String>,
    input: &Input,
) -> Command {
    // Windows: the steps as the runner account, never SYSTEM (runas.rs)
    let mut command = if cfg!(windows) {
        let mut c = Command::new(&tools.exporter);
        c.arg("run-as").arg(&tools.engine);
        c
    } else {
        Command::new(&tools.engine)
    };
    command
        .env_clear()
        .envs(&tools.env)
        .envs(tools.homes.keys().map(|name| (name, crate::guest::homes(workspace).join(name))))
        .envs(crate::guest::system_env())
        .env("PATH", &tools.path)
        .env("HOME", workspace.join(".ci-home"))
        .env("XDG_CONFIG_HOME", workspace.join(".ci-home/config"))
        .env("XDG_DATA_HOME", workspace.join(".ci-home/data"))
        // on the owner's box, the repository's cache disk, where the
        // engine keeps what `actions/cache` saves
        .env("XDG_CACHE_HOME", crate::guest::cache_home().unwrap_or_else(|| workspace.join(".ci-home/cache")))
        .env("CI", "true")
        .env("WRKFLW_FRESH_WORKSPACE", "1")
        .env("WRKFLW_EVERY_MATRIX_LEG", "1")
        .current_dir(workspace)
        .arg("--format")
        .arg("json");
    for (name, value) in secrets {
        command.env(name, value);
    }
    // every event value, unevaluated, in the engine's own environment
    if let Some(context) = &input.context {
        for (name, value) in &context.env {
            command.env(name, value);
        }
    }
    command
}

/// What the guest hears of a job before it ends
pub enum Early<'a> {
    /// once, the moment a step fails the job
    Failing,
    /// what the running step printed, or that a step began; masked
    Printed(&'a str),
}

/// What an event adds to the log as it is followed: a step's name when it
/// begins, then its lines
fn printed(event: &Value) -> Option<String> {
    match event["type"].as_str()? {
        "step_started" => Some(format!("> {}\n", event["step"].as_str()?)),
        "step_output" => Some(event["lines"].as_array()?.iter().filter_map(Value::as_str).map(|l| format!("{l}\n")).collect()),
        _ => None,
    }
}

/// Execute only inside an ephemeral VM. `workspace` is a fresh verified Git
/// bundle checkout on its encrypted disk. The caller owns the VM deadline.
pub fn run(
    tools: &Tools,
    workspace: &Path,
    input: &Input,
    secrets: &BTreeMap<String, String>,
    log: &Path,
    // told while the job still runs
    early: &mut dyn FnMut(Early),
) -> Result<Verdict, String> {
    input.validate()?;
    if actual_os() != input.target.os {
        return Err("guest OS differs from requested target".into());
    }
    if input.fork && !secrets.is_empty() {
        return Err("fork job cannot receive secrets".into());
    }
    for (name, value) in secrets {
        if name.is_empty()
            || name.len() > 255
            || !name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            || [
                "PATH",
                "HOME",
                "SHELL",
                "BASH_ENV",
                "ENV",
                "COMSPEC",
                "SYSTEMROOT",
                "CI",
            ]
            .contains(&name.as_str())
            || ["LD_", "DYLD_", "WRKFLW_", "XDG_", "GITHUB_", "PYTHON"]
                .iter()
                .any(|p| name.starts_with(p))
            || value.contains('\0')
        {
            return Err("secret cannot override guest engine process controls".into());
        }
    }
    let workflow = workspace.join(&input.workflow);
    let bytes = fs::read(&workflow).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_MANIFEST || digest(&bytes) != input.workflow_digest {
        return Err("workflow differs from signed input".into());
    }
    let mut document: yaml_serde::Value = yaml_serde::from_slice(&bytes).map_err(|e| e.to_string())?;
    // the owner's action lock: each `uses:` to its pinned commit, and git
    // sending GitHub's addresses to the Commonty copies (actions.rs)
    // GitHub's emulator action is the image's own emulator, so never fetched
    commonty_ci_workflow::images::emulator_steps(&mut document, &input.job_name)?;
    if let Some(lock) = &input.actions {
        let redirects = commonty_ci_workflow::actions::rewrite(&mut document, lock, commonty_ci_client::ENGINE_REV)?;
        write_git_config(workspace, &redirects)?;
    }
    check_actions(&document)?;
    // this job alone, with what the engine cannot know filled in; the signed
    // workflow is left as it is
    let given: Vec<&str> = secrets.keys().map(String::as_str).collect();
    commonty_ci_workflow::resolve::job_document(&mut document, &input.job_name, input.resolved.as_ref(), &given)?;
    let derived = workspace
        .parent()
        .ok_or("guest workspace parent")?
        .join("execution.yml");
    let write = |document: &yaml_serde::Value| -> Result<(), String> {
        fs::write(&derived, yaml_serde::to_string(document).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    };
    write(&document)?;
    let mut plan = base(tools, workspace, secrets, input);
    plan.args(["plan", "--runtime", "emulation", "--job", &input.job_name])
        .args(event_args(input))
        .arg(&derived);
    let result = plan.output().map_err(|e| e.to_string())?;
    if !result.status.success() || result.stdout.len() > MAX_MANIFEST {
        // kept in the job's own VM, which is thrown away with it: for a look
        // at a guest image while it is being made
        if let Some(root) = workspace.parent() {
            let _ = fs::write(root.join("plan.err"), &result.stderr);
        }
        return Err("workflow planning failed".into());
    }
    let plan: Value = serde_json::from_slice(&result.stdout).map_err(|e| e.to_string())?;
    check_plan(&plan, input)?;
    // Upstream deliberately destroys its run artifact store on return. Export
    // through its built-in download operation while that store still exists,
    // then copy from the ephemeral job workspace before it too is destroyed.
    // These adapter steps execute inside the same guest and receive no extra
    // authority. The original signed workflow bytes are kept unchanged.
    let mut executable = document;
    // what came from earlier jobs is not exported again as this job's
    let again: String = inherit_steps(&mut executable, &input.job_name, workspace)?
        .iter()
        .map(|n| format!("rm -rf '.commonty-ci-export/{n}'; "))
        .collect();
    let steps = executable
        .get_mut("jobs")
        .and_then(|j| j.get_mut(&input.job_name))
        .and_then(|j| j.get_mut("steps"))
        .and_then(yaml_serde::Value::as_sequence_mut)
        .ok_or("upstream reusable-job export requires a resolved workflow")?;
    steps.push(yaml_serde::to_value(serde_json::json!({
        "name":"Commonty: retain uploaded artifacts", "if":"${{ always() }}",
        "uses":format!("actions/download-artifact@commonty-engine-{}",commonty_ci_client::ENGINE_REV),
        "with":{"path":".commonty-ci-export"}
    })).map_err(|e|e.to_string())?);
    let helper = tools
        .exporter
        .to_str()
        .ok_or("guest exporter path encoding")?
        // Git for Windows' bash runs `C:/...` but not `C:\...` (found on home1)
        .replace('\\', "/")
        .replace('\'', "'\"'\"'");
    steps.push(
        yaml_serde::to_value(serde_json::json!({
            "name":"Commonty: persist artifact output", "if":"${{ always() }}", "shell":"bash",
            "run":format!("{again}'{helper}' collect-artifacts")
        }))
        .map_err(|e| e.to_string())?,
    );
    report_step(&mut executable, &input.job_name, &helper)?;
    event_env(&mut executable, input)?;
    oidc_env(&mut executable, &input.job_name, secrets)?;
    write(&executable)?;
    let file = fs::File::create(log).map_err(|e| e.to_string())?;
    let stderr_file = file.try_clone().map_err(|e| e.to_string())?;
    let mut command = base(tools, workspace, secrets, input);
    command
        .args([
            "run",
            "--runtime",
            "emulation",
            "--fresh-workspace",
            "--every-matrix-leg",
            "--job",
            &input.job_name,
            "--no-record",
            "--stream-output",
        ])
        .args(event_args(input))
        .arg(&derived)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Every error path terminates the engine before guest shutdown. An invalid
    // event never leaves the engine executing after result handling aborts.
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = Child(command.spawn().map_err(|e| e.to_string())?);
    let stderr = child.0.stderr.take().ok_or("missing engine stderr")?;
    let mut stderr_mask = crate::redact::Redactor::new(secrets.values().map(String::as_str));
    let stderr_worker = std::thread::spawn(move || stderr_mask.copy(stderr, stderr_file));
    let mut mask = crate::redact::Redactor::new(secrets.values().map(String::as_str));
    let stdout = child.0.stdout.take().ok_or("missing engine stdout")?;
    let mut reader = BufReader::new(stdout);
    let mut file = file;
    let mut terminal = None;
    let mut failed = false;
    let mut live_mask = crate::redact::Redactor::new(secrets.values().map(String::as_str));
    loop {
        let mut line = Vec::new();
        // Each machine event has a bounded metadata size. Logs/artifacts are
        // streamed separately; no total artifact size is imposed here.
        use std::io::Read;
        let n = (&mut reader)
            .take((MAX_MANIFEST + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if line.len() > MAX_MANIFEST {
            let _ = child.0.kill();
            let _ = child.0.wait();
            return Err("oversized engine event".into());
        }
        let event = serde_json::from_slice::<Value>(&line);
        // the finished step says all of it again
        if !event.as_ref().is_ok_and(|e| e["type"] == "step_output") {
            mask.push(&line, false, &mut file)
                .map_err(|e| e.to_string())?;
        }
        let event = event.map_err(|e| e.to_string())?;
        if let Some(text) = printed(&event) {
            let mut safe = Vec::new();
            live_mask.push(text.as_bytes(), false, &mut safe).map_err(|e| e.to_string())?;
            early(Early::Printed(&String::from_utf8_lossy(&safe)));
        }
        // `conclusion` is after the step's `continue-on-error`
        if !failed && event["type"] == "step_finished" && event["conclusion"] == "failure" {
            failed = true;
            early(Early::Failing);
        }
        if event["type"] == "run_finished" {
            if terminal.is_some() {
                let _ = child.0.kill();
                let _ = child.0.wait();
                return Err("multiple engine terminal events".into());
            }
            terminal = Some(match event["verdict"].as_str() {
                Some("verified") => Verdict::Verified,
                // the engine could not run the workflow: the job failed, and
                // its log (which says why) still goes back
                Some("failed") | Some("error") => Verdict::Failed,
                Some("partial") => Verdict::Partial,
                Some("nothing_checked") => Verdict::NothingChecked,
                _ => return Err("unknown engine verdict".into()),
            });
        }
    }
    let status = child.0.wait().map_err(|e| e.to_string())?;
    stderr_worker
        .join()
        .map_err(|_| "CI stderr reader stopped")?
        .map_err(|e| e.to_string())?;
    mask.push(&[], true, &mut file).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    let verdict = terminal.ok_or("engine did not report completed execution")?;
    if verdict == Verdict::Verified && !status.success() {
        return Err("engine exit disagrees with verdict".into());
    }
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::*;

    // what the guest's own service has in its environment stays there: the
    // engine, and so every step, is given the job's variables and no other
    #[cfg(unix)]
    #[test]
    fn a_job_is_given_its_own_variables_and_none_of_the_guests() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let engine = dir.path().join("engine");
        fs::write(&engine, "#!/bin/sh\nexport -p\n").unwrap();
        fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
        let tools = Tools {
            engine,
            git: "/git".into(),
            path: "/bin".into(),
            exporter: "/exporter".into(),
            artifacts: "/artifacts".into(),
            env: BTreeMap::from([("NIX_REMOTE".into(), "daemon".into())]),
            homes: BTreeMap::new(),
        };
        let input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
            "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
            "workflow_digest": "d".repeat(64), "job_name": "test",
            "engine_revision": commonty_ci_client::ENGINE_REV,
            "target": {"os": "Linux", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
            "timeout_seconds": 60, "private": true, "deployment": false, "fork": false,
            "network": "None", "effect": "Unknown", "event": "push", "branch": "main", "secrets": []
        }))
        .unwrap();
        // this test's own process has variables that must not come through
        assert!(std::env::vars().any(|(k, _)| k.starts_with("CARGO")));
        let given = BTreeMap::from([("DEPLOY_KEY".to_string(), "value".to_string())]);
        let said = base(&tools, dir.path(), &given, &input).output().unwrap();
        let said = String::from_utf8(said.stdout).unwrap();
        let mut names: Vec<&str> = said
            .lines()
            .filter_map(|l| l.strip_prefix("export ").or(l.strip_prefix("declare -x "))?.split('=').next())
            // the shell's own
            .filter(|n| !["PWD", "OLDPWD", "SHLVL", "_"].contains(n))
            .collect();
        names.sort();
        let want = ["CI", "DEPLOY_KEY", "HOME", "NIX_REMOTE", "PATH", "WRKFLW_EVERY_MATRIX_LEG", "WRKFLW_FRESH_WORKSPACE", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME"];
        assert_eq!(names, want);
    }

    #[test]
    fn a_running_step_is_followed_by_its_name_and_lines() {
        let event = |v: serde_json::Value| printed(&v);
        assert_eq!(event(serde_json::json!({ "type": "step_started", "step": "Build" })).as_deref(), Some("> Build\n"));
        assert_eq!(event(serde_json::json!({ "type": "step_output", "step": "Build", "lines": ["one", "two"] })).as_deref(), Some("one\ntwo\n"));
        assert_eq!(event(serde_json::json!({ "type": "step_finished", "step": "Build", "output": "one" })), None);
    }
    #[test]
    fn event_flags_follow_the_context() {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
            "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
            "workflow_digest": "d".repeat(64), "job_name": "test",
            "engine_revision": commonty_ci_client::ENGINE_REV,
            "target": {"os": "Linux", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
            "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
            "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "v1",
            "secrets": []
        }))
        .unwrap();
        assert_eq!(event_args(&input), ["--event", "push", "--branch", "v1"]);
        input.context = Some(commonty_ci_workflow::context::Context {
            tag: Some("v1".into()),
            changed: Some(vec!["a".into(), "b".into()]),
            ..Default::default()
        });
        assert_eq!(event_args(&input), ["--event", "push", "--tag", "v1", "--changed-files", "a,b"]);
        input.event = "pull_request".into();
        input.context = Some(commonty_ci_workflow::context::Context {
            base_branch: Some("main".into()),
            activity: Some("opened".into()),
            ..Default::default()
        });
        assert_eq!(
            event_args(&input),
            ["--event", "pull_request", "--branch", "v1", "--base-branch", "main", "--activity-type", "opened", "--no-strict-filter"]
        );
    }

    #[test]
    fn event_values_never_become_expressions() {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
            "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
            "workflow_digest": "d".repeat(64), "job_name": "test",
            "engine_revision": commonty_ci_client::ENGINE_REV,
            "target": {"os": "Linux", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
            "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
            "network": "Outbound", "effect": "Unknown", "event": "pull_request", "branch": "x",
            "secrets": []
        }))
        .unwrap();
        let mut context = commonty_ci_workflow::context::Context::default();
        for (k, v) in [
            ("GITHUB_EVENT_PULL_REQUEST_TITLE", "${{ secrets.X }}"),
            ("GITHUB_EVENT_PULL_REQUEST_BODY", "a ${{ github.token }} b"),
            ("GITHUB_EVENT_PULL_REQUEST_HEAD_REF", "x}}"),
            ("GITHUB_EVENT_NUMBER", "7"),
        ] {
            context.env.insert(k.into(), v.into());
        }
        input.context = Some(context);
        let mut doc: yaml_serde::Value =
            yaml_serde::from_str("on: pull_request\njobs: {test: {steps: []}}").unwrap();
        event_env(&mut doc, &input).unwrap();
        let text = yaml_serde::to_string(&doc).unwrap();
        assert!(!text.contains("${{"), "{text}");
        assert!(!text.contains("}}"), "{text}");
        assert_eq!(doc["env"]["GITHUB_EVENT_NUMBER"], yaml_serde::Value::String("7".into()));
        assert!(doc["env"].get("GITHUB_EVENT_PULL_REQUEST_TITLE").is_none());
        // the hostile values reach the engine's environment, unevaluated
        let tools = Tools {
            engine: "/bin/true".into(),
            git: "/bin/true".into(),
            path: "/bin".into(),
            exporter: "/bin/true".into(),
            artifacts: "/tmp".into(),
            // the image's own variables reach the steps; the executor's own
            // names win over them
            env: BTreeMap::from([("RUSTUP_HOME".into(), "/rust".into()), ("PATH".into(), "/image".into())]),
            homes: BTreeMap::from([("CARGO_HOME".into(), None)]),
        };
        let command = base(&tools, Path::new("/tmp"), &BTreeMap::new(), &input);
        let env: BTreeMap<_, _> = command
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?.to_string(), v?.to_str()?.to_string())))
            .collect();
        assert_eq!(env["GITHUB_EVENT_PULL_REQUEST_TITLE"], "${{ secrets.X }}");
        assert_eq!(env["RUSTUP_HOME"], "/rust");
        assert_eq!(env["CARGO_HOME"], "/homes/CARGO_HOME");
        assert_eq!(env["PATH"], "/bin");
    }

    #[test]
    fn the_report_step_reads_the_jobs_outputs() {
        let mut doc: yaml_serde::Value =
            yaml_serde::from_str("jobs: {a: {outputs: {x: '${{ steps.s.outputs.x }}'}, steps: []}}").unwrap();
        report_step(&mut doc, "a", "/bin/helper").unwrap();
        let step = &doc["jobs"]["a"]["steps"][0];
        assert_eq!(step["env"]["COMMONTY_OUTPUT_0"], yaml_serde::Value::String("${{ steps.s.outputs.x }}".into()));
        assert_eq!(step["env"]["COMMONTY_OUTPUT_NAMES"], yaml_serde::Value::String(r#"["x"]"#.into()));
        assert_eq!(step["run"], yaml_serde::Value::String("'/bin/helper' collect-report".into()));
        let mut doc: yaml_serde::Value = yaml_serde::from_str("jobs: {a: {outputs: {'${{ x }}': y}, steps: []}}").unwrap();
        assert!(report_step(&mut doc, "a", "h").is_err());
    }

    #[test]
    fn oidc_variables_only_with_a_grant() {
        let mut doc: yaml_serde::Value = yaml_serde::from_str("jobs: {deploy: {steps: []}}").unwrap();
        oidc_env(&mut doc, "deploy", &BTreeMap::new()).unwrap();
        assert!(doc["jobs"]["deploy"].get("env").is_none());
        let mut secrets = BTreeMap::new();
        secrets.insert(OIDC_TOKEN.to_string(), "grant".to_string());
        oidc_env(&mut doc, "deploy", &secrets).unwrap();
        let env = &doc["jobs"]["deploy"]["env"];
        assert_eq!(env["ACTIONS_ID_TOKEN_REQUEST_URL"], yaml_serde::Value::String(OIDC_URL.into()));
        assert_eq!(env[OIDC_TOKEN], yaml_serde::Value::String("${{ secrets.ACTIONS_ID_TOKEN_REQUEST_TOKEN }}".into()));
    }

    #[test]
    fn pinned_actions_point_git_at_the_copies() {
        let dir = std::env::temp_dir().join(format!("commonty-gitconfig-{}", std::process::id()));
        let redirects = vec![(
            "url.https://git.commonty.org/david/github--actions--checkout.git.insteadOf".to_string(),
            "https://github.com/actions/checkout.git".to_string(),
        )];
        write_git_config(&dir, &redirects).unwrap();
        let text = fs::read_to_string(dir.join(".ci-home/.gitconfig")).unwrap();
        assert_eq!(
            text,
            "[url \"https://git.commonty.org/david/github--actions--checkout.git\"]\n\tinsteadOf = https://github.com/actions/checkout.git\n"
        );
        assert!(write_git_config(&dir, &[("url.a\"b.insteadOf".into(), "x".into())]).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unpinned_or_expression_actions_do_not_resolve_implicitly() {
        for source in [
            "uses: actions/checkout@v4",
            "uses: '${{ inputs.action }}'",
            "uses: ./../private",
            "uses: docker://alpine:latest",
        ] {
            assert!(check_actions(&yaml_serde::from_str(source).unwrap()).is_err());
        }
        assert!(check_actions(
            &yaml_serde::from_str("uses: ./.commonty/actions/checkout").unwrap()
        )
        .is_ok());
    }
}

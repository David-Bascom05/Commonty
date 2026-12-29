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

/// Where the engine looks for the `action.yml` of a pinned commit before it
/// asks GitHub (its `WRKFLW_ACTION_CACHE_DIR`), beside the job's workspace
const ACTION_FILES: &str = "actions";

/// The name it looks for there (upstream's `disk_cache_file_name`)
fn action_file_name(action: &str, path: &str, commit: &str) -> String {
    let whole = if path.is_empty() { action.to_string() } else { format!("{action}/{path}") };
    let readable: String = whole.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(64).collect();
    format!("{readable}-{}.yml", digest(format!("{action}\n{path}\n{commit}").as_bytes()))
}

/// The `action.yml` of each action the job uses that is published on Commonty,
/// from its pinned commit there at `site`, laid where the engine looks first:
/// it knows no other place to ask than GitHub, which has never heard of them.
/// The folder, if there is any, else why one cannot be used.
fn action_files(tools: &Tools, workspace: &Path, document: &yaml_serde::Value, lock: &commonty_ci_workflow::actions::Lock, site: &str) -> Result<Option<PathBuf>, String> {
    use commonty_ci_workflow::{actions::{all, parse, Source, Uses}, event::SERVER};
    let folder = workspace.parent().ok_or("guest workspace parent")?.join(ACTION_FILES);
    let home = workspace.join(".ci-home");
    let copies = folder.join("copies");
    // only the settings written for this job count, never the checkout's own
    let git = |arguments: &[&str]| {
        let mut command = Command::new(&tools.git);
        command.env_clear().envs(&tools.env).envs(crate::guest::system_env()).env("PATH", &tools.path).env("HOME", &home)
            .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig")).env("GIT_TERMINAL_PROMPT", "0").arg("-C").arg(&copies).args(arguments);
        command.output().map_err(|e| format!("git: {e}"))
    };
    let mut made = std::collections::BTreeSet::new();
    for uses in all(document) {
        // each is its pinned commit by now (`rewrite`)
        let Ok(Uses::Remote { owner, repo, path, reference: commit, .. }) = parse(&uses) else { continue };
        let Some(pin) = lock.pins.values().find(|p| p.source == Source::Commonty && p.owner == owner && p.repo == repo && p.commit == commit) else { continue };
        if !made.insert(uses.clone()) {
            continue;
        }
        if made.len() == 1 {
            fs::create_dir_all(&copies).map_err(|e| e.to_string())?;
            if !git(&["init", "--quiet", "--bare", "."])?.status.success() {
                return Err("no place for the actions' files".into());
            }
        }
        let url = pin.clone_url().replacen(SERVER, site, 1);
        let got = git(&["fetch", "--quiet", "--no-tags", "--depth", "1", "--", &url, &commit])?;
        if !got.status.success() {
            return Err(format!("{owner}/{repo} could not be fetched from Commonty: {}", String::from_utf8_lossy(&got.stderr).trim()));
        }
        let at = if path.is_empty() { String::new() } else { format!("{path}/") };
        let file = ["action.yml", "action.yaml"].iter().find_map(|name| git(&["show", &format!("{commit}:{at}{name}")]).ok().filter(|o| o.status.success()));
        let file = file.ok_or_else(|| format!("{uses} has no action.yml"))?.stdout;
        // one the engine cannot read it would ask GitHub for
        let runs = yaml_serde::from_slice::<yaml_serde::Value>(&file).ok().and_then(|v| Some(v.get("runs")?.get("using")?.as_str()?.to_ascii_lowercase()));
        if file.len() > MAX_MANIFEST || !runs.is_some_and(|r| r == "composite" || r == "docker" || r.strip_prefix("node").is_some_and(|n| n.parse::<u8>().is_ok())) {
            return Err(format!("the action.yml of {uses} says nothing a job can run"));
        }
        fs::write(folder.join(action_file_name(&format!("{owner}/{repo}"), &path, &commit)), file).map_err(|e| e.to_string())?;
    }
    Ok((!made.is_empty()).then_some(folder))
}

/// GitHub's API, which the engine gives every job as GITHUB_API_URL
pub const GITHUB_API: &str = "https://api.github.com";
/// What a private repository's job gets in its place: a name that is nowhere
/// (RFC 2606), so a step that asks fails at once, and its error says so
pub const NO_GITHUB_API: &str = "https://github-api-off.invalid";
const NO_GITHUB_API_TOLD: &str = "\ncommonty: the job of a private repository is not given the address of GitHub's API. If a step needs it, write `env: GITHUB_API_URL: https://api.github.com` in the workflow, at its top or in the job.\n";
const API_VARIABLES: [&str; 2] = ["GITHUB_API_URL", "GITHUB_GRAPHQL_URL"];

/// The job of a private repository gets no address of GitHub's API unless its
/// workflow gives one (`env: GITHUB_API_URL: ...`) or its signed input does
/// (`github.api_url`, the repository's own setting). True when it got none
pub fn api_address(executable: &mut yaml_serde::Value, job: &str, input: &Input) -> Result<bool, String> {
    let github = input.context.as_ref().map(|c| &c.github);
    if !input.private || github.is_some_and(|g| g["event"]["repository"]["private"] == false || g["api_url"] == GITHUB_API) {
        return Ok(false);
    }
    // a workflow's own `env:` does not replace the engine's names; a job's does
    let top = executable.get("env").cloned().unwrap_or_default();
    let job = executable
        .get_mut("jobs")
        .and_then(|j| j.get_mut(job))
        .and_then(yaml_serde::Value::as_mapping_mut)
        .ok_or("the job is not a mapping")?;
    let key = yaml_serde::Value::String("env".into());
    if !job.contains_key(&key) {
        job.insert(key.clone(), yaml_serde::Value::Mapping(Default::default()));
    }
    let env = job.get_mut(&key).and_then(yaml_serde::Value::as_mapping_mut).ok_or("job env")?;
    let mut given = false;
    for name in API_VARIABLES {
        let name = yaml_serde::Value::String(name.into());
        if let Some(value) = env.get(&name).or_else(|| top.get(&name)).cloned() {
            env.insert(name, value);
            given = true;
        } else if !given {
            env.insert(name, NO_GITHUB_API.into());
        }
    }
    if given {
        return Ok(false);
    }
    // the engine works these out before the job's own names count
    unread(env);
    if let Some(top) = executable.get_mut("env").and_then(yaml_serde::Value::as_mapping_mut) {
        unread(top);
    }
    Ok(true)
}

/// `github.api_url` in an `env:` block's expressions read as withheld
fn unread(env: &mut yaml_serde::Mapping) {
    for (_, value) in env.iter_mut() {
        let Some(text) = value.as_str().filter(|t| t.contains("${{")) else { continue };
        let mut text = text.to_string();
        for name in ["api_url", "graphql_url"] {
            for written in [format!("github.{name}"), format!("github['{name}']")] {
                text = text.replace(&written, &format!("'{NO_GITHUB_API}'"));
            }
        }
        *value = text.into();
    }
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

/// Execute only inside an ephemeral VM. `workspace` is a fresh verified Git
/// bundle checkout on its encrypted disk. The caller owns the VM deadline.
pub fn run(
    tools: &Tools,
    workspace: &Path,
    input: &Input,
    secrets: &BTreeMap<String, String>,
    log: &Path,
    // told once, the moment a step fails the job, while it still runs
    failing: &mut dyn FnMut(),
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
        let redirects = commonty_ci_workflow::actions::rewrite(&mut document, lock)?;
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
    let withheld = api_address(&mut executable, &input.job_name, input)?;
    write(&executable)?;
    let mut file = fs::File::create(log).map_err(|e| e.to_string())?;
    let files = match input.actions.as_ref().map_or(Ok(None), |lock| action_files(tools, workspace, &executable, lock, commonty_ci_workflow::event::SERVER)) {
        Ok(files) => files,
        Err(why) => {
            use std::io::Write;
            failing();
            writeln!(file, "commonty: {why}").map_err(|e| e.to_string())?;
            return Ok(Verdict::Failed);
        }
    };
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
        ])
        .args(event_args(input))
        .arg(&derived)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(files) = files {
        command.env("WRKFLW_ACTION_CACHE_DIR", files);
    }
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
    let mut shown = false;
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
        mask.push(&line, false, &mut file)
            .map_err(|e| e.to_string())?;
        let event: Value = serde_json::from_slice(&line).map_err(|e| e.to_string())?;
        shown |= withheld && event["output"].as_str().is_some_and(|o| o.contains(NO_GITHUB_API.trim_start_matches("https://")));
        // `conclusion` is after the step's `continue-on-error`
        if !failed && event["type"] == "step_finished" && event["conclusion"] == "failure" {
            failed = true;
            failing();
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
    if shown && terminal != Some(Verdict::Verified) {
        use std::io::Write;
        file.write_all(NO_GITHUB_API_TOLD.as_bytes()).map_err(|e| e.to_string())?;
    }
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

    // the action's own files are the ones at its pin; one that is not there or
    // cannot be read is said, and never left for the engine to ask GitHub for
    #[cfg(unix)]
    #[test]
    fn an_action_on_commonty_is_read_from_its_pinned_copy() {
        use commonty_ci_workflow::actions::{rewrite, Lock, Pin, Source};
        let dir = std::env::temp_dir().join(format!("commonty-action-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (site, workspace) = (dir.join("site"), dir.join("workspace"));
        let kit = site.join("bob/kit.git");
        fs::create_dir_all(kit.join("sub")).unwrap();
        fs::create_dir_all(&workspace).unwrap();
        let git = |arguments: &[&str]| {
            let o = Command::new("git").arg("-C").arg(&kit).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]).args(arguments).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8(o.stdout).unwrap().trim().to_string()
        };
        git(&["init", "-q"]);
        fs::write(kit.join("action.yml"), "runs: {using: composite, steps: []} # pinned").unwrap();
        fs::write(kit.join("sub/action.yaml"), "runs: {using: node20, main: a.js}").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "one"]);
        let commit = git(&["rev-parse", "HEAD"]);
        fs::write(kit.join("action.yml"), "runs: {using: something}").unwrap();
        git(&["commit", "-qam", "two"]);
        let later = git(&["rev-parse", "HEAD"]);
        let path = std::env::var("PATH").unwrap();
        let tools = Tools { engine: "/bin/true".into(), git: "git".into(), path, exporter: "/bin/true".into(), artifacts: "/tmp".into(), env: BTreeMap::new(), homes: BTreeMap::new() };
        let files = |uses: &str, repo: &str, commit: &str, source: Source| {
            let pin = Pin { owner: "bob".into(), repo: repo.into(), reference: "v1".into(), source, commit: commit.into(), replaces: None };
            let lock = Lock::empty([1; 32], "garden").with(false, pin).unwrap();
            let mut document = yaml_serde::from_str(&format!("steps: [{{uses: {uses}}}]")).unwrap();
            rewrite(&mut document, &lock).unwrap();
            action_files(&tools, &workspace, &document, &lock, &format!("file://{}", site.display()))
        };
        let folder = files("bob/kit@v1", "kit", &commit, Source::Commonty).unwrap().unwrap();
        let read = |path: &str| fs::read_to_string(folder.join(action_file_name("bob/kit", path, &commit))).unwrap();
        assert!(read("").ends_with("# pinned"));
        files("bob/kit/sub@v1", "kit", &commit, Source::Commonty).unwrap().unwrap();
        assert!(read("sub").contains("node20"));
        assert!(files("bob/kit/none@v1", "kit", &commit, Source::Commonty).unwrap_err().contains("has no action.yml"));
        assert!(files("bob/kit@v1", "kit", &later, Source::Commonty).unwrap_err().contains("nothing a job can run"));
        assert!(files("bob/gone@v1", "gone", &commit, Source::Commonty).unwrap_err().contains("could not be fetched"));
        // GitHub's are the engine's to look for
        assert!(files("bob/kit@v1", "kit", &commit, Source::GitHub { copy: "ann/copy".into() }).unwrap().is_none());
        // the name is the one upstream makes
        assert!(action_file_name("bob/kit", "sub", &commit).starts_with("bob_kit_sub-"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_private_repositorys_job_gets_githubs_api_only_when_told() {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
            "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
            "workflow_digest": "d".repeat(64), "job_name": "a",
            "engine_revision": commonty_ci_client::ENGINE_REV,
            "target": {"os": "Linux", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
            "timeout_seconds": 60, "private": true, "deployment": false, "fork": false,
            "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "x",
            "secrets": []
        }))
        .unwrap();
        let run = |input: &Input, text: &str| {
            let mut doc: yaml_serde::Value = yaml_serde::from_str(text).unwrap();
            let withheld = api_address(&mut doc, "a", input).unwrap();
            let env = serde_json::to_value(&doc["jobs"]["a"]).unwrap()["env"].clone();
            (withheld, env["GITHUB_API_URL"].clone(), env["GITHUB_GRAPHQL_URL"].clone())
        };
        let plain = "jobs: {a: {steps: []}}";
        let off = (true, NO_GITHUB_API.into(), NO_GITHUB_API.into());
        // nothing known of the repository is as good as private
        assert_eq!(run(&input, plain), off);
        let mut context = commonty_ci_workflow::context::Context {
            github: serde_json::json!({"api_url": "https://git.commonty.org/api/v1", "event": {"repository": {"private": true}}}),
            ..Default::default()
        };
        input.context = Some(context.clone());
        assert_eq!(run(&input, plain), off);
        let mut doc: yaml_serde::Value =
            yaml_serde::from_str("env: {A: '${{ github.api_url }}/x', B: github.api_url}\njobs: {a: {env: {C: \"${{ github['graphql_url'] }}\"}, steps: []}}").unwrap();
        api_address(&mut doc, "a", &input).unwrap();
        assert_eq!(doc["env"]["A"], yaml_serde::Value::String(format!("${{{{ '{NO_GITHUB_API}' }}}}/x")));
        assert_eq!(doc["env"]["B"], yaml_serde::Value::String("github.api_url".into()));
        assert_eq!(doc["jobs"]["a"]["env"]["C"], yaml_serde::Value::String(format!("${{{{ '{NO_GITHUB_API}' }}}}")));
        // the workflow says so, at its top or in the job; the job's counts
        for text in [
            "env: {GITHUB_API_URL: here}\njobs: {a: {steps: []}}",
            "jobs: {a: {env: {GITHUB_API_URL: here}, steps: []}}",
            "env: {GITHUB_API_URL: there}\njobs: {a: {env: {GITHUB_API_URL: here}, steps: []}}",
        ] {
            assert_eq!(run(&input, text), (false, "here".into(), Value::Null), "{text}");
        }
        // the repository says so, or is public: the engine's own is left
        context.github["api_url"] = GITHUB_API.into();
        input.context = Some(context.clone());
        assert_eq!(run(&input, plain), (false, Value::Null, Value::Null));
        context.github = serde_json::json!({"api_url": "x", "event": {"repository": {"private": false}}});
        input.context = Some(context);
        assert_eq!(run(&input, plain), (false, Value::Null, Value::Null));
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

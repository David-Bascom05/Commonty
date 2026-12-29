// A repository's environments (docs/design/git.md, Environments): one signed
// record a name, in the owner's private storage, filed under the repository's
// own id and not its name, so that a rename or making it public, by an older
// app too, leaves them where they are. The device that sends a job asks them,
// not the workflow and not the box.

use crate::area::{Area, Private};
use crate::repo::{locate, Fresh};
use crate::storage::Storage;
use commonty_ci_workflow::glob;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub(crate) const DIR: &str = "ci-environments";
const DOMAIN: &[u8] = b"commonty git environment\0";
pub const MOST: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub name: String,
    /// patterns of the branches (`refs/tags/...` for tags) that may deploy
    /// to it; none, the default branch alone
    #[serde(default)]
    pub branches: Vec<String>,
    /// each run waits until the owner approves it
    #[serde(default)]
    pub approve: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    account: [u8; 32],
    /// the repository's id
    rid: [u8; 16],
    environment: Environment,
    signer: [u8; 32],
    signature: String,
}

impl Record {
    fn message(&self) -> Vec<u8> {
        let mut m = DOMAIN.to_vec();
        m.extend(serde_json::to_vec(&(&self.account, &self.rid, &self.environment, &self.signer)).unwrap_or_default());
        m
    }

    fn signed_by_its_signer(&self) -> bool {
        let Ok(key) = VerifyingKey::from_bytes(&self.signer) else { return false };
        let Some(sig) = unhex64(&self.signature) else { return false };
        key.verify_strict(&self.message(), &Signature::from_bytes(&sig)).is_ok()
    }
}

/// The key that says it signed this environment
pub(crate) fn signer_named(bytes: &[u8]) -> Option<[u8; 32]> {
    serde_json::from_slice::<Record>(bytes).ok().map(|r| r.signer)
}

fn unhex64(s: &str) -> Option<[u8; 64]> {
    let (a, b) = s.split_at_checked(64)?;
    let mut out = [0; 64];
    out[..32].copy_from_slice(&crate::record::unhex32(a)?);
    out[32..].copy_from_slice(&crate::record::unhex32(b)?);
    Some(out)
}

/// Letters, digits, `-`, `_` and `.`, not starting with `.`: names do not
/// differ by case, as on GitHub
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn path(name: &str) -> String {
    format!("{DIR}/{}", name.to_ascii_lowercase())
}

fn owned(c: &mut dyn Storage, repo: &str) -> Result<(), String> {
    locate(c, repo).0.map(|_| ()).ok_or_else(|| "no such repository".into())
}

/// Where a repository's environments and their secrets are filed; none until
/// it has an id, which the first environment gives it
pub(crate) fn home(c: &mut dyn Storage, repo: &str) -> Result<Option<String>, String> {
    let (_, meta) = locate(c, repo).0.ok_or("no such repository")?;
    Ok(meta.rid.map(|rid| folder(&rid)))
}

fn folder(rid: &[u8; 16]) -> String {
    format!(".rid-{}", crate::record::hex(rid))
}

/// The environments of a repository being deleted, and their secrets
pub(crate) fn forget(c: &mut dyn Storage, rid: &[u8; 16]) -> Result<(), String> {
    let under = format!("git/{}/", folder(rid));
    let paths: Vec<String> = c.list().into_iter().map(|l| l.path).filter(|p| p.starts_with(&under)).collect();
    for path in paths {
        c.delete(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The environment of that name; one that cannot be read, or is not signed by
/// one of the owner's devices for this repository, is an error, never "open"
pub fn get(c: &mut dyn Storage, repo: &str, name: &str) -> Result<Option<Environment>, String> {
    let (_, meta) = locate(c, repo).0.ok_or("no such repository")?;
    let Some(rid) = meta.rid.filter(|_| name_ok(name)) else { return Ok(None) };
    let owner = c.owner();
    let signers = c.signers();
    let home = folder(&rid);
    let mut a = Private::new(c, &home);
    if !a.names(DIR).iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return Ok(None);
    }
    let bytes = a.get(&path(name))?;
    let record: Record = serde_json::from_slice(&bytes).map_err(|e| format!("the environment {name}: {e}"))?;
    let ours = record.account == owner
        && record.rid == rid
        && record.environment.name.eq_ignore_ascii_case(name)
        && signers.counts(&record.signer, || crate::record::id_of(&bytes))
        && record.signed_by_its_signer();
    if !ours {
        return Err(format!("the environment {name} is not signed by this account"));
    }
    Ok(Some(record.environment))
}

pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Environment>, String> {
    let Some(home) = home(c, repo)? else { return Ok(Vec::new()) };
    let mut names = Private::new(c, &home).names(DIR);
    names.sort();
    let mut out = Vec::new();
    for name in names {
        out.extend(get(c, repo, &name)?);
    }
    Ok(out)
}

pub fn set(c: &mut dyn Storage, repo: &str, environment: Environment, fresh: &Fresh) -> Result<(), String> {
    owned(c, repo)?;
    if !name_ok(&environment.name) {
        return Err("an environment's name is letters, digits, -, _ and ., at most 64".into());
    }
    if environment.branches.len() > 32 || environment.branches.iter().any(|p| p.is_empty() || p.len() > 1024) {
        return Err("at most 32 branches".into());
    }
    for pattern in &environment.branches {
        glob::check(pattern)?;
    }
    let rid = crate::talk::ensure_rid(c, repo, fresh)?;
    let home = folder(&rid);
    let held = Private::new(c, &home).names(DIR);
    if held.len() >= MOST && !held.iter().any(|n| n.eq_ignore_ascii_case(&environment.name)) {
        return Err("a repository has at most 32 environments".into());
    }
    // one that does not count is not written over
    if held.iter().any(|n| n.eq_ignore_ascii_case(&environment.name)) {
        get(c, repo, &environment.name).map_err(|_| crate::left_out::waits(&format!("an environment {}", environment.name)))?;
    }
    let signer = c.device_key();
    let mut record = Record { account: c.owner(), rid, environment, signer: signer.public(), signature: String::new() };
    record.signature = crate::record::hex(&signer.sign(&record.message()));
    let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
    let mut a = Private::new(c, &home);
    a.put_all(None, &[(path(&record.environment.name), bytes)])?;
    a.done()
}

/// The environment and its secrets gone
pub fn delete(c: &mut dyn Storage, repo: &str, name: &str) -> Result<(), String> {
    if get(c, repo, name)?.is_none() {
        return Err("no such environment".into());
    }
    crate::secrets::delete_environment(c, repo, name)?;
    let home = home(c, repo)?.ok_or("no such environment")?;
    let mut a = Private::new(c, &home);
    a.delete(&path(name))?;
    a.done()
}

/// What an environment says of a job that names it
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    Go,
    /// for the owner to approve this run
    Wait,
    Refuse(String),
}

/// `git_ref` and `pull` are the run's, worked out by this device
pub fn judge(environment: &Environment, git_ref: &str, default_branch: &str, pull: bool, approved: bool) -> Gate {
    let name = &environment.name;
    if pull {
        return Gate::Refuse(format!("a pull request's run cannot use the environment {name}"));
    }
    let branch = git_ref.strip_prefix("refs/heads/");
    let allowed = if environment.branches.is_empty() {
        branch == Some(default_branch)
    } else {
        environment.branches.iter().any(|pattern| {
            let text = if pattern.starts_with("refs/") { Some(git_ref) } else { branch };
            let mut budget = glob::Budget::new(1 << 20);
            text.is_some_and(|t| glob::matches(pattern, t, &mut budget) == Ok(true))
        })
    };
    if !allowed {
        return Gate::Refuse(format!("{git_ref} may not deploy to the environment {name}"));
    }
    if environment.approve && !approved {
        return Gate::Wait;
    }
    Gate::Go
}

/// The gate for a queued job that names an environment
pub fn gate(c: &mut dyn Storage, spec: &crate::dispatch::JobSpec, approved: bool) -> Result<Gate, String> {
    let Some(name) = &spec.environment else { return Ok(Gate::Go) };
    let Some(environment) = get(c, &spec.repo, name)? else {
        return Ok(Gate::Refuse(format!("there is no environment {name}: make it in the repository's settings")));
    };
    let (meta, _) = locate(c, &spec.repo);
    let (_, meta) = meta.ok_or("no such repository")?;
    let git_ref = spec.context.github["ref"].as_str().unwrap_or_default();
    Ok(judge(&environment, git_ref, &meta.default_branch, spec.pull.is_some() || spec.fork, approved))
}

/// The queued jobs as their environments say now: those that may be sent, and
/// those refused, each with why. One waiting for approval, or whose
/// environment cannot be read, is in neither: it stays queued
pub type Sifted = (Vec<crate::dispatch::JobSpec>, Vec<(crate::dispatch::JobSpec, String)>);

pub fn sift(c: &mut dyn Storage, queue: &crate::dispatch::Queue, jobs: Vec<crate::dispatch::JobSpec>) -> Result<Sifted, String> {
    let runs = queue.runs();
    let (mut go, mut refused) = (Vec::new(), Vec::new());
    for spec in jobs {
        if spec.environment.is_none() {
            go.push(spec);
            continue;
        }
        match gate(c, &spec, runs.approved(&spec)?) {
            Ok(Gate::Go) => go.push(spec),
            Ok(Gate::Wait) => {}
            Ok(Gate::Refuse(why)) => refused.push((spec, why)),
            // unreadable: nothing is given on a guess
            Err(e) => eprintln!("job {} of {}: not sent: {e}", spec.job_name, spec.repo),
        }
    }
    Ok((go, refused))
}

/// A queued run that waits for the owner
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Waiting {
    pub run: String,
    pub environment: String,
    pub job: String,
    pub commit: String,
    pub branch: String,
}

pub fn waiting(c: &mut dyn Storage, queue: &crate::dispatch::Queue, repo: &str) -> Result<Vec<Waiting>, String> {
    let runs = queue.runs();
    let mut out = Vec::new();
    for spec in queue.list().into_iter().filter(|s| s.repo == repo && s.runs != "wait") {
        let (Some(environment), Some(run)) = (spec.environment.clone(), spec.run_key.clone()) else { continue };
        if gate(c, &spec, runs.approved(&spec)?)? == Gate::Wait {
            let job = spec.name.clone().unwrap_or_else(|| spec.job_name.clone());
            out.push(Waiting { run, environment, job, commit: spec.commit, branch: spec.branch });
        }
    }
    Ok(out)
}

/// The owner approves a waiting run for one environment
pub fn approve(c: &mut dyn Storage, queue: &crate::dispatch::Queue, repo: &str, run: &str, environment: &str) -> Result<(), String> {
    let asked = waiting(c, queue, repo)?.into_iter().any(|w| w.run == run && w.environment.eq_ignore_ascii_case(environment));
    if !asked {
        return Err("no such run waiting".into());
    }
    queue.runs().approve(run, environment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ref_passes_only_the_patterns_and_a_pull_request_never() {
        let open = |branches: &[&str], approve| Environment { name: "release".into(), branches: branches.iter().map(|b| b.to_string()).collect(), approve };
        let go = |e: &Environment, r, pull, approved| judge(e, r, "main", pull, approved) == Gate::Go;
        let default = open(&[], false);
        assert!(go(&default, "refs/heads/main", false, false));
        assert!(!go(&default, "refs/heads/next", false, false));
        assert!(!go(&default, "refs/tags/main", false, false));
        assert!(!go(&default, "refs/heads/main", true, true));
        let some = open(&["release/*", "refs/tags/v*"], false);
        assert!(go(&some, "refs/heads/release/1", false, false));
        assert!(go(&some, "refs/tags/v1", false, false));
        assert!(!go(&some, "refs/heads/main", false, false));
        assert!(!go(&some, "refs/heads/v1", false, false));
        assert!(!go(&some, "refs/pull/4/merge", false, false));
        let asked = open(&[], true);
        assert_eq!(judge(&asked, "refs/heads/main", "main", false, false), Gate::Wait);
        assert!(go(&asked, "refs/heads/main", false, true));
        // approval does not pass a ref the patterns refuse
        assert!(matches!(judge(&asked, "refs/heads/next", "main", false, true), Gate::Refuse(_)));
    }
}

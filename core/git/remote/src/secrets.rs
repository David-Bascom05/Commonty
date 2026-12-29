// A repository's CI secrets (docs/design/ci.md, Secrets): one signed record
// (commonty_ci_workflow::secrets) a name, kept in the owner's private
// storage, never beside a public repository, so no box holds them but inside
// a job's sealed delivery. A secret may be held to some branches and some
// workflows. Nothing here is ever given to a run of a pull request from a
// fork.

use crate::area::{Area, Private};
use crate::repo::locate;
use crate::storage::Storage;
use commonty_ci_workflow::graph::OnFailure;
use commonty_ci_workflow::secrets::{name_ok, Scope, SecretRecord};
use crypto_box::SecretKey;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub(crate) const DIR: &str = "ci-secrets";
// an environment's, a folder each; names do not differ by case
pub(crate) const OF_ENVIRONMENTS: &str = "ci-env-secrets";

fn folder(environment: Option<&str>) -> Result<String, String> {
    match environment {
        None => Ok(DIR.into()),
        Some(e) if crate::environments::name_ok(e) => Ok(format!("{OF_ENVIRONMENTS}/{}", e.to_ascii_lowercase())),
        Some(_) => Err("no such environment".into()),
    }
}

// where the secrets are filed, and the name their records are signed for: the
// repository's own, or for an environment's the place its id gives
fn filed(c: &mut dyn Storage, repo: &str, environment: Option<&str>) -> Result<String, String> {
    match environment {
        None => Ok(repo.into()),
        Some(_) => crate::environments::home(c, repo)?.ok_or_else(|| "no such environment".into()),
    }
}

fn scope(repo: &str, environment: Option<&str>) -> Scope {
    match environment {
        None => Scope::Repository(repo.into()),
        Some(e) => Scope::Environment(repo.into(), e.to_ascii_lowercase()),
    }
}
pub const MOST: usize = 100;

/// A record with the key its value is sealed to: what keeps both from anyone
/// else is the owner's storage
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    record: SecretRecord,
    key: [u8; 32],
}

/// A secret without its value
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Named {
    pub name: String,
    pub branches: Vec<String>,
    pub workflows: Vec<String>,
    pub set: u64,
}

/// One given to a job
pub struct Given {
    pub name: String,
    pub value: Zeroizing<String>,
    /// what the job's signed input names it by
    pub reference: String,
}

fn random() -> Result<[u8; 32], String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

fn owned(c: &mut dyn Storage, repo: &str) -> Result<(), String> {
    locate(c, repo).0.map(|_| ()).ok_or_else(|| "no such repository".into())
}

/// Every record that holds: named as its file, this repository's (or that
/// environment's of it), signed by one of the owner's devices
fn read(c: &mut dyn Storage, repo: &str, environment: Option<&str>) -> Result<Vec<Kept>, String> {
    owned(c, repo)?;
    let dir = folder(environment)?;
    let filed = match environment {
        None => repo.to_string(),
        // a repository with no id has no environment, and so none of their secrets
        Some(_) => match crate::environments::home(c, repo)? {
            Some(home) => home,
            None => return Ok(Vec::new()),
        },
    };
    let owner = c.owner();
    let signers = c.signers();
    let mut a = Private::new(c, &filed);
    let mut out = Vec::new();
    for name in a.names(&dir).into_iter().filter(|n| name_ok(n)).take(MOST) {
        let bytes = a.get(&format!("{dir}/{name}"))?;
        let Ok(kept) = serde_json::from_slice::<Kept>(&bytes) else { continue };
        let r = &kept.record;
        let here = match (&r.scope, environment) {
            (Scope::Repository(n), None) => commonty_git_core::name::same_repo(n, &filed),
            (Scope::Environment(n, e), Some(want)) => commonty_git_core::name::same_repo(n, &filed) && e.eq_ignore_ascii_case(want),
            _ => false,
        };
        if here && r.name == name && r.account == owner && !r.deleted && r.verify() && signers.counts(&r.signer, || crate::record::id_of(&bytes)) {
            out.push(kept);
        }
    }
    Ok(out)
}

/// The key that says it signed this secret
pub(crate) fn signer_named(bytes: &[u8]) -> Option<[u8; 32]> {
    serde_json::from_slice::<Kept>(bytes).ok().map(|k| k.record.signer)
}

fn write(c: &mut dyn Storage, repo: &str, kept: &Kept) -> Result<(), String> {
    let bytes = serde_json::to_vec(kept).map_err(|e| e.to_string())?;
    let environment = match &kept.record.scope {
        Scope::Environment(_, e) => Some(e.as_str()),
        _ => None,
    };
    let dir = folder(environment)?;
    let filed = filed(c, repo, environment)?;
    let mut a = Private::new(c, &filed);
    a.put_all(None, &[(format!("{dir}/{}", kept.record.name), bytes)])?;
    a.done()
}

#[allow(clippy::too_many_arguments)]
fn seal(c: &dyn Storage, filed: &str, environment: Option<&str>, name: &str, value: &str, branches: &[String], workflows: &[String], now: u64) -> Result<Kept, String> {
    if branches.len() > 32 || workflows.len() > 32 || branches.iter().chain(workflows).any(|p| p.is_empty() || p.len() > 1024) {
        return Err("at most 32 branches and 32 workflows".into());
    }
    for pattern in branches {
        commonty_ci_workflow::glob::check(pattern)?;
    }
    let secret = SecretKey::from(random()?);
    let signer = c.device_key();
    let throwaway = ed25519_dalek::SigningKey::from_bytes(&random()?);
    let mut record = SecretRecord::seal(c.owner(), scope(filed, environment), name, now, value, &[secret.public_key().to_bytes()], &throwaway)?;
    record.branches = branches.to_vec();
    record.workflows = workflows.to_vec();
    let record = record.signed_by(signer.public(), &|m| signer.sign(m));
    Ok(Kept { record, key: secret.to_bytes() })
}

// The repository's choice of what a failed job does to the others, beside
// its secrets; none is the default by event
const ON_FAILURE: &str = "ci-settings/on-failure";

pub fn choice(word: &str) -> Option<OnFailure> {
    match word {
        "finish" => Some(OnFailure::Finish),
        "stop" => Some(OnFailure::Stop),
        _ => None,
    }
}

pub fn on_failure(c: &mut dyn Storage, repo: &str) -> Option<OnFailure> {
    owned(c, repo).ok()?;
    choice(std::str::from_utf8(&Private::new(c, repo).get(ON_FAILURE).ok()?).ok()?)
}

pub fn set_on_failure(c: &mut dyn Storage, repo: &str, to: Option<OnFailure>) -> Result<(), String> {
    owned(c, repo)?;
    let mut a = Private::new(c, repo);
    match to {
        Some(to) => a.put_all(None, &[(ON_FAILURE.into(), if to == OnFailure::Stop { b"stop".to_vec() } else { b"finish".to_vec() })])?,
        None if a.names("ci-settings").iter().any(|n| n == "on-failure") => a.delete(ON_FAILURE)?,
        None => {}
    }
    a.done()
}

// One that is stored and does not count is not written over: a device that
// left set it, and what it had signed was not looked at yet
fn not_waiting(c: &mut dyn Storage, repo: &str, environment: Option<&str>, name: &str, held: &[Kept]) -> Result<(), String> {
    let (dir, filed) = (folder(environment)?, filed(c, repo, environment)?);
    if held.iter().all(|k| k.record.name != name) && Private::new(c, &filed).names(&dir).iter().any(|n| n == name) {
        return Err(crate::left_out::waits(&format!("a secret {name}")));
    }
    Ok(())
}

/// Sets (or replaces) a repository's secret
#[allow(clippy::too_many_arguments)]
pub fn set(c: &mut dyn Storage, repo: &str, name: &str, value: &str, branches: &[String], workflows: &[String], now: u64) -> Result<(), String> {
    owned(c, repo)?;
    let held = read(c, repo, None)?;
    if held.len() >= MOST && !held.iter().any(|k| k.record.name == name) {
        return Err("a repository holds at most 100 secrets".into());
    }
    not_waiting(c, repo, None, name, &held)?;
    let kept = seal(c, repo, None, name, value, branches, workflows, now)?;
    write(c, repo, &kept)
}

/// Sets (or replaces) a secret of an environment: its rules are the
/// environment's
pub fn set_in(c: &mut dyn Storage, repo: &str, environment: &str, name: &str, value: &str, now: u64) -> Result<(), String> {
    if crate::environments::get(c, repo, environment)?.is_none() {
        return Err("no such environment".into());
    }
    let held = read(c, repo, Some(environment))?;
    if held.len() >= MOST && !held.iter().any(|k| k.record.name == name) {
        return Err("an environment holds at most 100 secrets".into());
    }
    not_waiting(c, repo, Some(environment), name, &held)?;
    let filed = filed(c, repo, Some(environment))?;
    let kept = seal(c, &filed, Some(environment), name, value, &[], &[], now)?;
    write(c, repo, &kept)
}

pub fn delete(c: &mut dyn Storage, repo: &str, name: &str) -> Result<(), String> {
    remove(c, repo, None, name)
}

pub fn delete_in(c: &mut dyn Storage, repo: &str, environment: &str, name: &str) -> Result<(), String> {
    remove(c, repo, Some(environment), name)
}

pub(crate) fn delete_environment(c: &mut dyn Storage, repo: &str, environment: &str) -> Result<(), String> {
    let dir = folder(Some(environment))?;
    let filed = filed(c, repo, Some(environment))?;
    for name in Private::new(c, &filed).names(&dir) {
        remove(c, repo, Some(environment), &name)?;
    }
    Ok(())
}

fn remove(c: &mut dyn Storage, repo: &str, environment: Option<&str>, name: &str) -> Result<(), String> {
    owned(c, repo)?;
    let dir = folder(environment)?;
    if !name_ok(name) {
        return Err("no such secret".into());
    }
    let filed = filed(c, repo, environment)?;
    let mut a = Private::new(c, &filed);
    if !a.names(&dir).iter().any(|n| n == name) {
        return Err("no such secret".into());
    }
    a.delete(&format!("{dir}/{name}"))?;
    a.done()
}

pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Named>, String> {
    named(c, repo, None)
}

pub fn list_in(c: &mut dyn Storage, repo: &str, environment: &str) -> Result<Vec<Named>, String> {
    named(c, repo, Some(environment))
}

fn named(c: &mut dyn Storage, repo: &str, environment: Option<&str>) -> Result<Vec<Named>, String> {
    let mut out: Vec<Named> = read(c, repo, environment)?
        .into_iter()
        .map(|k| Named { name: k.record.name, branches: k.record.branches, workflows: k.record.workflows, set: k.record.seq })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// What one run of a job gets: of the secrets it names, those its branch and
/// workflow may have, and those of the environment it has passed
/// (environments.rs), which replace a repository's of the same name. `fork`:
/// a pull request from outside, which gets none.
#[allow(clippy::too_many_arguments)]
pub fn for_job(
    c: &mut dyn Storage,
    repo: &str,
    names: &std::collections::BTreeSet<String>,
    // the run's full ref: a secret held to branches goes only to a branch's
    // own run, never a tag's or a pull request's
    git_ref: &str,
    workflow: &str,
    fork: bool,
    environment: Option<&str>,
) -> Result<Vec<Given>, String> {
    if fork || names.is_empty() {
        return Ok(vec![]);
    }
    let branch = git_ref.strip_prefix("refs/heads/");
    let mut chosen = std::collections::BTreeMap::new();
    for kept in read(c, repo, None)? {
        let on_branch = kept.record.branches.is_empty() || branch.is_some();
        if on_branch && kept.record.allows(branch.unwrap_or(""), workflow) {
            chosen.insert(kept.record.name.clone(), kept);
        }
    }
    if let Some(environment) = environment {
        chosen.extend(read(c, repo, Some(environment))?.into_iter().map(|k| (k.record.name.clone(), k)));
    }
    let mut out = Vec::new();
    for (name, kept) in chosen.into_iter().filter(|(n, _)| names.contains(n)) {
        let value = kept.record.open(&SecretKey::from(kept.key))?;
        out.push(Given { name, value, reference: crate::record::hex(&random()?) });
    }
    Ok(out)
}

/// Every value a job of these names could have held, whatever the rules say
/// now: what its results are masked with
pub fn values(c: &mut dyn Storage, repo: &str, names: &std::collections::BTreeSet<String>, environment: Option<&str>) -> Result<Vec<Zeroizing<String>>, String> {
    let mut held = read(c, repo, None)?;
    if let Some(environment) = environment.filter(|e| crate::environments::name_ok(e)) {
        held.extend(read(c, repo, Some(environment))?);
    }
    held.into_iter().filter(|k| names.contains(&k.record.name)).map(|k| k.record.open(&SecretKey::from(k.key))).collect()
}

/// The secrets of a repository being renamed, sealed and signed again for its
/// new name, and the old ones gone (its environments' stay: they are filed
/// under its id)
pub fn renamed(c: &mut dyn Storage, repo: &str, to: &str, held: Vec<Held>) -> Result<(), String> {
    for h in held {
        let kept = seal(c, to, None, &h.0.name, &h.1, &h.0.branches, &h.0.workflows, h.0.set)?;
        write(c, to, &kept)?;
        let mut a = Private::new(c, repo);
        a.delete(&format!("{DIR}/{}", h.0.name))?;
        a.done()?;
    }
    Ok(())
}

pub struct Held(Named, Zeroizing<String>);

/// Read before the old name's records go (rename)
pub fn held(c: &mut dyn Storage, repo: &str) -> Result<Vec<Held>, String> {
    let mut out = Vec::new();
    for k in read(c, repo, None)? {
        let value = k.record.open(&SecretKey::from(k.key))?;
        let named = Named { name: k.record.name, branches: k.record.branches, workflows: k.record.workflows, set: k.record.seq };
        out.push(Held(named, value));
    }
    Ok(out)
}

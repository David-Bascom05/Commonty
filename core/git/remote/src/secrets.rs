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

const DIR: &str = "ci-secrets";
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

/// Every record that holds: named as its file, this repository's, signed by
/// one of the owner's devices
fn read(c: &mut dyn Storage, repo: &str) -> Result<Vec<Kept>, String> {
    owned(c, repo)?;
    let owner = c.owner();
    let signers = c.signers();
    let mut a = Private::new(c, repo);
    let mut out = Vec::new();
    for name in a.names(DIR).into_iter().filter(|n| name_ok(n)).take(MOST) {
        let Ok(kept) = serde_json::from_slice::<Kept>(&a.get(&format!("{DIR}/{name}"))?) else { continue };
        let r = &kept.record;
        let here = matches!(&r.scope, Scope::Repository(n) if commonty_git_core::name::same_repo(n, repo));
        if here && r.name == name && r.account == owner && !r.deleted && r.verify() && signers.accepts(&r.signer) {
            out.push(kept);
        }
    }
    Ok(out)
}

fn write(c: &mut dyn Storage, repo: &str, kept: &Kept) -> Result<(), String> {
    let bytes = serde_json::to_vec(kept).map_err(|e| e.to_string())?;
    let mut a = Private::new(c, repo);
    a.put_all(None, &[(format!("{DIR}/{}", kept.record.name), bytes)])?;
    a.done()
}

fn seal(c: &dyn Storage, repo: &str, name: &str, value: &str, branches: &[String], workflows: &[String], now: u64) -> Result<Kept, String> {
    if branches.len() > 32 || workflows.len() > 32 || branches.iter().chain(workflows).any(|p| p.is_empty() || p.len() > 1024) {
        return Err("at most 32 branches and 32 workflows".into());
    }
    for pattern in branches {
        commonty_ci_workflow::glob::check(pattern)?;
    }
    let secret = SecretKey::from(random()?);
    let signer = c.device_key();
    let throwaway = ed25519_dalek::SigningKey::from_bytes(&random()?);
    let mut record = SecretRecord::seal(c.owner(), Scope::Repository(repo.into()), name, now, value, &[secret.public_key().to_bytes()], &throwaway)?;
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

/// Sets (or replaces) a repository's secret
#[allow(clippy::too_many_arguments)]
pub fn set(c: &mut dyn Storage, repo: &str, name: &str, value: &str, branches: &[String], workflows: &[String], now: u64) -> Result<(), String> {
    owned(c, repo)?;
    let held = read(c, repo)?;
    if held.len() >= MOST && !held.iter().any(|k| k.record.name == name) {
        return Err("a repository holds at most 100 secrets".into());
    }
    let kept = seal(c, repo, name, value, branches, workflows, now)?;
    write(c, repo, &kept)
}

pub fn delete(c: &mut dyn Storage, repo: &str, name: &str) -> Result<(), String> {
    owned(c, repo)?;
    if !name_ok(name) {
        return Err("no such secret".into());
    }
    let mut a = Private::new(c, repo);
    if !a.names(DIR).iter().any(|n| n == name) {
        return Err("no such secret".into());
    }
    a.delete(&format!("{DIR}/{name}"))?;
    a.done()
}

pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Named>, String> {
    let mut out: Vec<Named> = read(c, repo)?
        .into_iter()
        .map(|k| Named { name: k.record.name, branches: k.record.branches, workflows: k.record.workflows, set: k.record.seq })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// What one run of a job gets: of the secrets it names, those its branch and
/// workflow may have. `fork`: a pull request from outside, which gets none.
pub fn for_job(
    c: &mut dyn Storage,
    repo: &str,
    names: &std::collections::BTreeSet<String>,
    // the run's full ref: a secret held to branches goes only to a branch's
    // own run, never a tag's or a pull request's
    git_ref: &str,
    workflow: &str,
    fork: bool,
) -> Result<Vec<Given>, String> {
    if fork || names.is_empty() {
        return Ok(vec![]);
    }
    let branch = git_ref.strip_prefix("refs/heads/");
    let mut out = Vec::new();
    for kept in read(c, repo)? {
        let on_branch = kept.record.branches.is_empty() || branch.is_some();
        if names.contains(&kept.record.name) && on_branch && kept.record.allows(branch.unwrap_or(""), workflow) {
            let value = kept.record.open(&SecretKey::from(kept.key))?;
            out.push(Given { name: kept.record.name, value, reference: crate::record::hex(&random()?) });
        }
    }
    Ok(out)
}

/// The secrets of a repository being renamed, sealed and signed again for
/// its new name, and the old ones gone
pub fn renamed(c: &mut dyn Storage, repo: &str, to: &str, held: Vec<Held>) -> Result<(), String> {
    for h in held {
        let kept = seal(c, to, &h.0.name, &h.1, &h.0.branches, &h.0.workflows, h.0.set)?;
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
    read(c, repo)?
        .into_iter()
        .map(|k| {
            let value = k.record.open(&SecretKey::from(k.key))?;
            Ok(Held(Named { name: k.record.name, branches: k.record.branches, workflows: k.record.workflows, set: k.record.seq }, value))
        })
        .collect()
}

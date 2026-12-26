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

/// The environments that have secrets of their own: a site's live build and
/// its previews' (docs/design/sites.md, Secrets). None is the repository's.
pub const ENVIRONMENTS: [&str; 2] = ["production", "preview"];

fn place(repo: &str, environment: Option<&str>) -> Result<(String, Scope), String> {
    match environment {
        None => Ok((DIR.into(), Scope::Repository(repo.into()))),
        Some(e) if ENVIRONMENTS.contains(&e) => Ok((format!("{DIR}-{e}"), Scope::Environment(repo.into(), e.into()))),
        Some(e) => Err(format!("{e}: no such environment")),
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

/// Every record that holds: named as its file, this repository's, signed by
/// one of the owner's devices
fn read(c: &mut dyn Storage, repo: &str, environment: Option<&str>) -> Result<Vec<Kept>, String> {
    owned(c, repo)?;
    let (dir, _) = place(repo, environment)?;
    let owner = c.owner();
    let signers = c.signers();
    let mut a = Private::new(c, repo);
    let mut out = Vec::new();
    for name in a.names(&dir).into_iter().filter(|n| name_ok(n)).take(MOST) {
        let Ok(kept) = serde_json::from_slice::<Kept>(&a.get(&format!("{dir}/{name}"))?) else { continue };
        let r = &kept.record;
        let here = match &r.scope {
            Scope::Repository(n) => environment.is_none() && commonty_git_core::name::same_repo(n, repo),
            Scope::Environment(n, e) => environment == Some(e.as_str()) && commonty_git_core::name::same_repo(n, repo),
            Scope::Account => false,
        };
        if here && r.name == name && r.account == owner && !r.deleted && r.verify() && signers.accepts(&r.signer) {
            out.push(kept);
        }
    }
    Ok(out)
}

fn write(c: &mut dyn Storage, repo: &str, environment: Option<&str>, kept: &Kept) -> Result<(), String> {
    let (dir, _) = place(repo, environment)?;
    let bytes = serde_json::to_vec(kept).map_err(|e| e.to_string())?;
    let mut a = Private::new(c, repo);
    a.put_all(None, &[(format!("{dir}/{}", kept.record.name), bytes)])?;
    a.done()
}

#[allow(clippy::too_many_arguments)]
fn seal(c: &dyn Storage, repo: &str, environment: Option<&str>, name: &str, value: &str, branches: &[String], workflows: &[String], now: u64) -> Result<Kept, String> {
    if branches.len() > 32 || workflows.len() > 32 || branches.iter().chain(workflows).any(|p| p.is_empty() || p.len() > 1024) {
        return Err("at most 32 branches and 32 workflows".into());
    }
    for pattern in branches {
        commonty_ci_workflow::glob::check(pattern)?;
    }
    let secret = SecretKey::from(random()?);
    let signer = c.device_key();
    let throwaway = ed25519_dalek::SigningKey::from_bytes(&random()?);
    let mut record = SecretRecord::seal(c.owner(), place(repo, environment)?.1, name, now, value, &[secret.public_key().to_bytes()], &throwaway)?;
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

/// Sets (or replaces) a repository's secret, or one environment's
#[allow(clippy::too_many_arguments)]
pub fn set(c: &mut dyn Storage, repo: &str, environment: Option<&str>, name: &str, value: &str, branches: &[String], workflows: &[String], now: u64) -> Result<(), String> {
    owned(c, repo)?;
    let held = read(c, repo, environment)?;
    if held.len() >= MOST && !held.iter().any(|k| k.record.name == name) {
        return Err("a repository holds at most 100 secrets".into());
    }
    let kept = seal(c, repo, environment, name, value, branches, workflows, now)?;
    write(c, repo, environment, &kept)
}

pub fn delete(c: &mut dyn Storage, repo: &str, environment: Option<&str>, name: &str) -> Result<(), String> {
    owned(c, repo)?;
    if !name_ok(name) {
        return Err("no such secret".into());
    }
    let (dir, _) = place(repo, environment)?;
    let mut a = Private::new(c, repo);
    if !a.names(&dir).iter().any(|n| n == name) {
        return Err("no such secret".into());
    }
    a.delete(&format!("{dir}/{name}"))?;
    a.done()
}

pub fn list(c: &mut dyn Storage, repo: &str, environment: Option<&str>) -> Result<Vec<Named>, String> {
    let mut out: Vec<Named> = read(c, repo, environment)?
        .into_iter()
        .map(|k| Named { name: k.record.name, branches: k.record.branches, workflows: k.record.workflows, set: k.record.seq })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// What one run of a job gets: of the secrets it names, those its branch and
/// workflow may have, its environment's before the repository's. `fork`: a pull request from outside, which gets none.
#[allow(clippy::too_many_arguments)]
pub fn for_job(
    c: &mut dyn Storage,
    repo: &str,
    environment: Option<&str>,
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
    let mut held = read(c, repo, None)?;
    if let Some(e) = environment.filter(|e| ENVIRONMENTS.contains(e)) {
        held.extend(read(c, repo, Some(e))?);
    }
    let mut out = std::collections::BTreeMap::new();
    for kept in held {
        let on_branch = kept.record.branches.is_empty() || branch.is_some();
        if names.contains(&kept.record.name) && on_branch && kept.record.allows(branch.unwrap_or(""), workflow) {
            let value = kept.record.open(&SecretKey::from(kept.key))?;
            let given = Given { name: kept.record.name.clone(), value, reference: crate::record::hex(&random()?) };
            out.insert(kept.record.name, given);
        }
    }
    Ok(out.into_values().collect())
}

/// The secrets of a repository being renamed, sealed and signed again for
/// its new name, and the old ones gone
pub fn renamed(c: &mut dyn Storage, repo: &str, to: &str, held: Vec<Held>) -> Result<(), String> {
    for h in held {
        let kept = seal(c, to, h.2, &h.0.name, &h.1, &h.0.branches, &h.0.workflows, h.0.set)?;
        write(c, to, h.2, &kept)?;
        let mut a = Private::new(c, repo);
        a.delete(&format!("{}/{}", place(repo, h.2)?.0, h.0.name))?;
        a.done()?;
    }
    Ok(())
}

pub struct Held(Named, Zeroizing<String>, Option<&'static str>);

/// Read before the old name's records go (rename)
pub fn held(c: &mut dyn Storage, repo: &str) -> Result<Vec<Held>, String> {
    let mut out = Vec::new();
    for environment in std::iter::once(None).chain(ENVIRONMENTS.map(Some)) {
        for k in read(c, repo, environment)? {
            let value = k.record.open(&SecretKey::from(k.key))?;
            out.push(Held(Named { name: k.record.name, branches: k.record.branches, workflows: k.record.workflows, set: k.record.seq }, value, environment));
        }
    }
    Ok(out)
}

/// The ways a value is commonly written: as it is, in a JSON string, in an
/// address, in hex, and in base64 wherever it starts in what is encoded.
/// One that is changed otherwise (compressed, split, encrypted) is not known.
pub fn forms(value: &str) -> Vec<Zeroizing<String>> {
    use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
    use base64::Engine as _;
    let mut out = vec![Zeroizing::new(value.to_string())];
    let json = Zeroizing::new(serde_json::Value::from(value).to_string());
    out.push(Zeroizing::new(json[1..json.len() - 1].to_string()));
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    out.push(Zeroizing::new(value.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()));
    out.push(Zeroizing::new(crate::record::hex(value.as_bytes())));
    for before in 0..3 {
        let mut bytes = Zeroizing::new(vec![0u8; before]);
        bytes.extend_from_slice(value.as_bytes());
        // only the letters that the value alone decides
        let (from, to) = ((before * 8).div_ceil(6), bytes.len() * 8 / 6);
        for encoded in [STANDARD_NO_PAD.encode(&bytes[..]), URL_SAFE_NO_PAD.encode(&bytes[..])] {
            out.push(Zeroizing::new(Zeroizing::new(encoded)[from..to].to_string()));
        }
    }
    out.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    out.dedup_by(|a, b| a.as_str() == b.as_str());
    // a short one is known only as it is
    out.retain(|f| f.len() >= 4 || (!value.is_empty() && f.as_str() == value));
    out
}

/// Whether `bytes` hold one of `forms`: read once, whatever their number
pub fn holds(bytes: &[u8], forms: &[Zeroizing<String>]) -> bool {
    let mut starts = vec![false; 1 << 16];
    let start = |b: &[u8]| usize::from(b[0]) << 8 | usize::from(b[1]);
    let forms: Vec<&[u8]> = forms.iter().map(|f| f.as_bytes()).filter(|f| f.len() >= 4).collect();
    forms.iter().for_each(|f| starts[start(f)] = true);
    bytes.windows(2).enumerate().any(|(n, w)| starts[start(w)] && forms.iter().any(|f| bytes[n..].starts_with(f)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_known_however_it_is_commonly_written() {
        use base64::Engine as _;
        let value = "p@ss/w0rd\"+line\ntwo?";
        let forms = forms(value);
        let std = base64::engine::general_purpose::STANDARD;
        let url = base64::engine::general_purpose::URL_SAFE;
        let mut written = vec![value.to_string(), serde_json::json!({ "key": value }).to_string(), "x=p%40ss%2Fw0rd%22%2Bline%0Atwo%3F&y".into(), crate::record::hex(value.as_bytes())];
        for before in ["", "a", "ab", "abc", "user:"] {
            for after in ["", "z", "zz"] {
                let whole = format!("{before}{value}{after}");
                written.extend([std.encode(&whole), url.encode(&whole)]);
            }
        }
        for w in written {
            assert!(holds(format!("<script>{w}</script>").as_bytes(), &forms), "{w}");
        }
        for other in ["", "p", "p@ss/w0rd", "nothing of it here"] {
            assert!(!holds(other.as_bytes(), &forms), "{other}");
        }
    }
}

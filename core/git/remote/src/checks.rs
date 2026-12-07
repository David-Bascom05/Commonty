// Check records (docs/design/ci.md, Checks) kept beside the repository's
// records: each the runner's signed check carrying the signed assignment of
// its run. The owner's device assigned the run (it sent the job to its own
// box), so an assignment counts only when its assigner is one of the
// owner's signing devices; the runner's signature is the check's own. What
// a required check reads is `commonty_ci_workflow::checks::for_commit`.

use crate::record::{hex, id_of};
use crate::repo::{area, locate, Fresh};
use crate::storage::Storage;
use commonty_ci_workflow::checks::{for_commit, Check, Counted};
use std::collections::{BTreeMap, BTreeSet};

const MOST_CHECKS: usize = 16_384;

fn key_of(h: &str) -> Option<[u8; 32]> {
    if h.len() != 64 {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..64).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect();
    bytes?.try_into().ok()
}

fn holds(c: &dyn Storage, check: &Check) -> bool {
    let signers = c.signers();
    check.signatures_hold() && key_of(&check.assignment.assigner).is_some_and(|k| signers.accepts(&k))
}

/// Keeps a runner's check for the repository: its signatures must hold and
/// its run must have been assigned by one of the owner's devices.
pub fn store(c: &mut dyn Storage, repo: &str, check: &Check, fresh: &Fresh) -> Result<(), String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    if check.assignment.repository.split_once('/').map(|(_, r)| r) != Some(repo) {
        return Err("the check names another repository".into());
    }
    if !holds(c, check) {
        return Err("the check's signatures do not hold, or its run was not assigned by this account".into());
    }
    let b = serde_json::to_vec(check).map_err(|e| e.to_string())?;
    let mut a = area(c, repo, public);
    a.put_all(None, &[(format!("checks/{}", hex(&id_of(&b))), b)])?;
    a.done()
}

/// Every check kept that holds
pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Check>, String> {
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let mut out = Vec::new();
    let raw: Vec<Vec<u8>> = {
        let mut a = area(c, repo, public);
        a.names("checks")
            .into_iter()
            .take(MOST_CHECKS)
            .filter_map(|n| {
                let b = a.get(&format!("checks/{n}")).ok()?;
                (hex(&id_of(&b)) == n).then_some(b)
            })
            .collect()
    };
    for b in raw {
        if let Ok(check) = serde_json::from_slice::<Check>(&b) {
            if holds(c, &check) {
                out.push(check);
            }
        }
    }
    Ok(out)
}

/// What branch protection's required checks read for one commit. `machines`:
/// runner key -> the account owning it, as the fleet's records say.
pub fn required(
    c: &mut dyn Storage,
    repo: &str,
    full_name: &str,
    commit: &str,
    author: &str,
    machines: &BTreeMap<String, String>,
    elsewhere: bool,
) -> Result<Vec<Counted>, String> {
    let all = list(c, repo)?;
    let assigners: BTreeSet<String> = all.iter().map(|k| k.assignment.assigner.clone()).collect();
    Ok(for_commit(&all, full_name, commit, author, &assigners, machines, elsewhere))
}

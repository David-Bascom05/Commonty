// Check records (docs/design/ci.md, Checks) kept beside the repository's
// records: each the runner's signed check carrying the signed assignment of
// its run. The owner's device assigned the run (it sent the job to its own
// box), so an assignment counts only when its assigner is one of the
// owner's signing devices; the runner's signature is the check's own. What
// a required check reads is `commonty_ci_workflow::checks::for_commit`.

use crate::record::{hex, id_of};
use crate::repo::{area, locate, Fresh};
use crate::storage::Storage;
use commonty_ci_workflow::checks::{for_commit, owners, Check, Counted, Ownership};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const MOST_CHECKS: usize = 16_384;
const MOST_OWNERS: usize = 4096;

/// The fleet's controller key and fleet, pinned by the process at start (the
/// app from fleet.json, the box from its configuration): statements of who
/// owns a runner verify only against these. Unset, none verifies, and the
/// rule "a machine the author doesn't own" is never met (fails closed).
static PINS: OnceLock<(String, String)> = OnceLock::new();
pub fn pin_controller(controller: &str, fleet: &str) {
    let _ = PINS.set((controller.to_string(), fleet.to_string()));
}

/// How the device asks the controller "does this author own this runner"
/// (the app sets it: core/control/worker, runner-owner). The box never asks.
type Asker = dyn Fn(&str, &str) -> Result<Ownership, String> + Send + Sync;
static ASK: OnceLock<Box<Asker>> = OnceLock::new();
pub fn set_asker(ask: Box<Asker>) {
    let _ = ASK.set(ask);
}

/// The controller's statements about the runners of `commit`'s checks and
/// `author` (account hex), asked by the device where none newer than the
/// run is kept, and kept beside the checks (`owners/`) for the box and
/// other readers: each verifies against the pinned controller key wherever
/// it is read.
pub fn ask_owners(c: &mut dyn Storage, repo: &str, commit: &str, author: &str) -> Result<usize, String> {
    let (Some(ask), Some((controller, fleet))) = (ASK.get(), PINS.get()) else { return Ok(0) };
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let held = list(c, repo)?;
    let kept = owners(&list_owners(c, repo), controller, fleet, author);
    let mut new = Vec::new();
    let runners: BTreeSet<(String, u64)> = held.iter()
        .filter(|k| k.assignment.commit == commit)
        .map(|k| (k.assignment.runner.clone(), k.assignment.issued))
        .collect();
    for (runner, issued) in runners {
        if kept.get(&runner).is_some_and(|(_, at)| *at >= issued) {
            continue;
        }
        let o = ask(&runner, author)?;
        if o.runner != runner || o.author != author || !o.verify(controller, fleet) {
            return Err("the controller's answer about a runner does not verify".into());
        }
        let b = serde_json::to_vec(&o).map_err(|e| e.to_string())?;
        new.push((format!("owners/{}", hex(&id_of(&b))), b));
    }
    if new.is_empty() {
        return Ok(0);
    }
    let n = new.len();
    let mut a = area(c, repo, public);
    a.put_all(None, &new)?;
    a.done()?;
    Ok(n)
}

fn list_owners(c: &mut dyn Storage, repo: &str) -> Vec<Ownership> {
    let (_, public) = locate(c, repo);
    let mut a = area(c, repo, public);
    read_owners(a.as_mut())
}

fn read_owners(a: &mut dyn crate::area::Area) -> Vec<Ownership> {
    a.names("owners")
        .into_iter()
        .take(MOST_OWNERS)
        .filter_map(|n| {
            let b = a.get(&format!("owners/{n}")).ok()?;
            (hex(&id_of(&b)) == n).then_some(())?;
            serde_json::from_slice::<Ownership>(&b).ok()
        })
        .collect()
}

/// For `author`, each runner's owner as the pinned controller said
fn verified(statements: &[Ownership], author: &str) -> BTreeMap<String, (bool, u64)> {
    match PINS.get() {
        Some((controller, fleet)) => owners(statements, controller, fleet, author),
        None => BTreeMap::new(),
    }
}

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

/// What branch protection's required checks read for one commit, for a pull
/// request by `author` (account hex): who owns each runner is the
/// controller's signed statements kept beside the checks.
pub fn required(
    c: &mut dyn Storage,
    repo: &str,
    full_name: &str,
    commit: &str,
    author: &str,
    elsewhere: bool,
) -> Result<Vec<Counted>, String> {
    let all = list(c, repo)?;
    let assigners: BTreeSet<String> = all.iter().map(|k| k.assignment.assigner.clone()).collect();
    let said = verified(&list_owners(c, repo), author);
    Ok(for_commit(&all, full_name, commit, author, &assigners, &said, elsewhere))
}

/// The checks a repository holds, as branch protection reads them (git.md,
/// Branch protection): each whose signatures hold and whose run one of the
/// owner's devices assigned. Read the same way by the device and the box.
#[derive(Clone)]
pub struct Held {
    pub checks: Vec<Check>,
    pub assigners: BTreeSet<String>,
    /// owner/name
    pub repository: String,
    /// the same under the names the repository had before (repo::NAMES)
    pub former: BTreeSet<String>,
    /// the controller's statements of who owns which runner (`owners/`)
    pub owners: Vec<Ownership>,
}

impl Held {
    pub fn none() -> Held {
        Held { checks: vec![], assigners: BTreeSet::new(), repository: String::new(), former: BTreeSet::new(), owners: vec![] }
    }

    /// From the repository's records (`checks/`), against the owner's signers
    pub fn from_area(area: &mut dyn crate::area::Area, signers: &commonty_storage::keys::Signers, repository: String) -> Held {
        let mut checks = Vec::new();
        for n in area.names("checks").into_iter().take(MOST_CHECKS) {
            let Ok(b) = area.get(&format!("checks/{n}")) else { continue };
            if hex(&id_of(&b)) != n {
                continue;
            }
            if let Ok(c) = serde_json::from_slice::<Check>(&b) {
                if c.signatures_hold() && key_of(&c.assignment.assigner).is_some_and(|k| signers.accepts(&k)) {
                    checks.push(c);
                }
            }
        }
        let assigners = checks.iter().map(|k| k.assignment.assigner.clone()).collect();
        let owners = read_owners(area);
        let keys = crate::repo::former_keys(area);
        let user = repository.split('/').next().unwrap_or_default();
        let named = |r: &str| r.split_once('/').is_some_and(|(u, n)| u == user && keys.contains(&commonty_git_core::name::repo_key(n)));
        let former = checks.iter().map(|k| k.assignment.repository.clone()).filter(|r| *r != repository && named(r)).collect();
        Held { checks, assigners, repository, former, owners }
    }

    /// Only the runs that gave a result: a cancelled one is none
    pub fn results(mut self) -> Held {
        self.checks.retain(|c| c.conclusion != commonty_ci_workflow::checks::Conclusion::Cancelled);
        self
    }

    /// What a required check reads for one commit of a pull request by
    /// `author` (account hex; None outside a pull request): the newest held
    /// run of each (workflow, name), and whether it ran on the author's
    /// machine, as the pinned controller's statements say. A runner with no
    /// statement, or one older than the run, counts as the author's (the
    /// rule "a machine the author doesn't own" fails closed).
    pub fn runs(&self, commit: &str, author: Option<&str>) -> Vec<commonty_git_core::protect::CheckRun> {
        let said = author.map(|a| verified(&self.owners, a)).unwrap_or_default();
        let under = |name: &str| for_commit(&self.checks, name, commit, author.unwrap_or(""), &self.assigners, &said, false);
        // run numbers count within one name; across names, when it was issued
        let mut newest: BTreeMap<(String, String), Counted> = BTreeMap::new();
        for c in std::iter::once(&self.repository).chain(&self.former).flat_map(|n| under(n)) {
            let key = (c.workflow.clone(), c.name.clone());
            if newest.get(&key).is_none_or(|n| n.issued < c.issued) {
                newest.insert(key, c);
            }
        }
        newest
            .into_values()
            .map(|c| commonty_git_core::protect::CheckRun {
                name: c.name.into_bytes(),
                workflow: c.workflow.into_bytes(),
                passed: c.passed,
                authors_machine: c.authors_machine,
            })
            .collect()
    }
}

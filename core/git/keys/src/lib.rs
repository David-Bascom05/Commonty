//! Git for programs that hold a limited key (docs/design/git.md, Programs):
//! stock git over HTTP on this computer's loopback. A key names its
//! repositories and what it may do with them; this computer checks it and
//! writes with its own key, as for the `git` command.

pub mod server;

use commonty_accounts_limited::check::{check, Answer, Ask, Checker, Permit};
use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::rules::{Grant, Maker, Now, Reach};
use commonty_accounts_limited::services::{Actions, Place, Repository};
use commonty_accounts_limited::store::Store;
use commonty_git::device::Settings;
use commonty_git::repo::{locate, Fresh};
use commonty_git::storage::Storage;
use commonty_git::talk::ensure_rid;
use sha2::{Digest, Sha256};
use std::path::Path;

/// What a key calls a repository: the random id in its signed record, kept
/// through renames and never a later repository's of the same name.
pub fn thing(rid: &[u8; 16]) -> [u8; 32] {
    Sha256::new().chain_update(b"commonty git repository\0").chain_update(rid).finalize().into()
}

/// The id of the repository that has the name `repo` now, if it has one.
pub fn id_of(c: &mut dyn Storage, repo: &str) -> Option<[u8; 16]> {
    locate(c, repo).0.and_then(|(_, m)| m.rid)
}

/// That id, written into the repository's record if it has none yet (as its
/// first issue does).
pub fn give_id(c: &mut dyn Storage, dir: &Path, repo: &str) -> Result<[u8; 16], String> {
    let fresh = Fresh::sync(c, Settings::seen(dir, repo)?);
    let rid = ensure_rid(c, repo, &fresh)?;
    if let Some((_, m)) = locate(c, repo).0 {
        Settings::remember(dir, repo, m.seq)?;
    }
    Ok(rid)
}

/// A ref as a key's limits name it: a branch by its name, another ref whole.
pub fn part(refname: &str) -> &str {
    refname.strip_prefix("refs/heads/").unwrap_or(refname)
}

/// What a person gives a new key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct May {
    /// Push commits and make branches; without it the key only reads.
    pub write: bool,
    pub force: bool,
    pub delete: bool,
}

impl May {
    fn actions(self) -> Vec<Repository> {
        let mut a = vec![Repository::Fetch];
        if self.write {
            a.extend([Repository::CreateBranch, Repository::Push]);
            if self.force {
                a.push(Repository::ForcePush);
            }
            if self.delete {
                a.push(Repository::DeleteBranch);
            }
        }
        a
    }
}

/// The most one push of a key may carry.
pub const MOST_PUSH: u64 = 2 << 30;

/// A new key's grant: the named repositories, every branch of them.
pub fn grant(name: &str, repos: &[[u8; 16]], may: May, life: u64, now: u64) -> Grant {
    let mut actions: Vec<String> = may.actions().iter().map(|a| a.def().id.to_string()).collect();
    actions.sort();
    Grant {
        name: name.into(),
        reach: repos.iter().map(|r| Reach { service: Repository::SERVICE.id.into(), thing: thing(r), parts: vec!["*".into()] }).collect(),
        actions,
        // nobody is at a program to be asked: what was chosen is done
        level: Level::All,
        no_asking: false,
        made: now,
        ends: now.saturating_add(life),
        from: Vec::new(),
        max_bytes: MOST_PUSH,
    }
}

/// The one door: a permit, or nothing. Every request of a key comes through.
pub fn door(checker: &Checker, ask: &Ask<Repository>, now: &Now) -> Option<Permit<Repository>> {
    match check(checker, ask, now) {
        Ok(Answer::Go(permit)) => Some(permit),
        _ => None,
    }
}

/// Whether the key `id` of this computer's store may do `action` to the
/// repository `thing` now.
pub fn may(keys: &Store, id: &str, thing: [u8; 32], action: Repository, part: &str, adds: u64, time: u64) -> Option<Permit<Repository>> {
    keys.keep_fresh(time);
    let live = keys.live.read().unwrap_or_else(|p| p.into_inner());
    let checker = Checker { place: Place::Device, list: &live.list, seen: &live.seen, space: None };
    let ask = Ask { key: id, action, thing, part, adds, frees: 0 };
    let permit = door(&checker, &ask, &Now { time, addr: None, maker: Maker::Own, stored: 0 })?;
    keys.used.lock().unwrap_or_else(|p| p.into_inner()).insert(id.into(), time);
    Some(permit)
}

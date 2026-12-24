//! Git for programs with a limited key (docs/design/git.md, Programs), on this
//! computer. The keys are this device's one store (buckets.rs); what checks
//! them and serves is `commonty_git_keys`; here is only how a request reaches
//! the account's repositories, and what the screens ask.

use crate::git::GitExt;
use commonty_app_device::buckets::{keys, Holds};
use commonty_accounts_limited::rules::{Grant, DEFAULT_LIFE, MAX_LIFE};
use commonty_accounts_limited::store::{Made, Store};
use commonty_agent::proto::{Request, Risk};
use commonty_agent::server::Reply;
use commonty_git_keys::server::{serve as listen, Owner, Running};
use commonty_git_keys::{give_id, grant, id_of, thing, May};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use commonty_git_keys::server::PORT;

/// What the screens ask.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    List {},
    Key {
        name: String,
        repos: Vec<String>,
        write: bool,
        force: bool,
        delete: bool,
        /// the rights beyond git's own, none unless said
        #[serde(default)]
        pulls: bool,
        #[serde(default)]
        releases: bool,
        #[serde(default)]
        packages: bool,
        #[serde(default)]
        workflows: bool,
        /// when it ends, in seconds since 1970; a month from now if not said
        #[serde(default)]
        ends: Option<u64>,
    },
    Replace { id: String },
    Stop { id: String },
    /// the tokens of CI jobs that are out, and one stopped
    Jobs {},
    StopJob { id: String },
}

struct Own<H>(H);

impl<H: Holds> Own<H> {
    fn local(&self) -> Result<commonty_git::app::Local, String> {
        let device = self.0.device();
        Ok(crate::git::local(device, &device.dir.join("git"), &self.username()?))
    }
}

impl<H: Holds> Owner for Own<H> {
    fn username(&self) -> Result<String, String> {
        let bound = self.0.device().bound().filter(|b| !b.joining);
        bound.map(|b| b.username).ok_or_else(|| "this device is not signed in to an account".into())
    }

    fn handle(&self, req: Request, input: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        let device = self.0.device();
        device.unlocked_here()?;
        // issues and pull requests as the window does them: numbered, and
        // their authors checked
        if let Request::GitTalk { action } = req {
            let action = crate::git::action(action).map_err(|e| format!("not an action: {e}"))?;
            return device.git(action).map(Reply::Json);
        }
        let local = self.local()?;
        device.order_ready();
        let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| {
            device.with_client_mut(|c| {
                f(c);
                Ok(())
            })
        };
        commonty_git::serve::handle(&with, &local, req, input, confirm)
    }

    fn id(&self, repo: &str) -> Result<Option<[u8; 16]>, String> {
        self.0.device().with_client_mut(|c| {
            if let Err(e) = c.sync() {
                eprintln!("git: not synced first: {e}");
            }
            Ok(id_of(c, repo))
        })
    }

    fn copy(&self, repo: &str) -> Result<PathBuf, String> {
        Ok(self.local()?.bare(repo))
    }

    fn scratch(&self) -> Result<PathBuf, String> {
        let dir = self.0.device().dir.join("git").join("tmp");
        commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }
}

fn now() -> Result<u64, String> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).map_err(|e| e.to_string())
}

fn reaches_git(g: &Grant) -> bool {
    g.reach.iter().any(|r| r.service == "repo")
}

/// Starts the address if it is not up and there is a key for it: the app
/// calls this while unlocked.
pub fn serve<H: Holds>(held: &H, port: u16) -> Result<(), String> {
    held.device().unlocked_here()?;
    let keys = keys(held)?;
    if !keys.keys().iter().any(|(_, g, _)| reaches_git(g) && g.job.is_none()) {
        return Ok(());
    }
    address(held, keys.clone(), port)?;
    keys.keep_used()
}

/// One thing a screen asks, answered with what it then shows.
pub fn act<H: Holds>(held: &H, port: u16, action: Action) -> Result<Value, String> {
    held.device().unlocked_here()?;
    let keys = keys(held)?;
    let now = now()?;
    // a job's token lets no program in: nothing is served for these
    if matches!(action, Action::Jobs {} | Action::StopJob { .. }) {
        let is_job = |id: &str| keys.keys().iter().any(|(k, g, _)| k == id && g.job.is_some());
        if let Action::StopJob { id } = &action {
            if !is_job(id) {
                return Err("no such job's token".into());
            }
            keys.stop(id, now)?;
        }
        let jobs: Vec<Value> = keys
            .keys()
            .into_iter()
            .filter(|(_, g, _)| g.ends > now)
            .filter_map(|(id, g, _)| Some(json!({ "id": id, "run": g.job?, "name": g.name, "actions": g.actions })))
            .collect();
        return Ok(json!({ "jobs": jobs }));
    }
    let at = address(held, keys.clone(), port)?;
    let owner = Own(held.clone());
    // the repositories, each with its id if it has one
    let listed = || {
        held.device().with_client_mut(|c| Ok(commonty_git::repo::list(c).iter().map(|m| (m.repo.clone(), m.rid)).collect::<Vec<_>>()))
    };
    owner.handle(Request::GitRepos, None, &mut |_| Ok(false))?;
    // the one time a secret leaves: to the screen that asked for the key
    let mut made: Option<Made> = None;
    match action {
        Action::List {} => {}
        Action::Key { name, repos: chosen, write, force, delete, pulls, releases, packages, workflows, ends } => {
            let mine = listed()?;
            if chosen.is_empty() || !chosen.iter().all(|r| mine.iter().any(|(n, _)| n == r)) {
                return Err("choose repositories of yours for the key".into());
            }
            let device = held.device();
            device.order_ready();
            let dir = device.dir.join("git");
            let ids = device.with_client_mut(|c| chosen.iter().map(|r| give_id(c, &dir, r)).collect::<Result<Vec<_>, _>>())?;
            let life = match ends {
                None => DEFAULT_LIFE,
                Some(at) if at > now && at - now <= MAX_LIFE => at - now,
                Some(at) if at > now => return Err("a key lasts at most a year".into()),
                Some(_) => return Err("choose an end date in the future".into()),
            };
            made = Some(keys.make(grant(&name, &ids, May { write, force, delete, pulls, releases, packages, workflows }, life, now), now)?);
        }
        Action::Replace { id } => made = Some(keys.replace(&id, now)?),
        Action::Stop { id } => keys.stop(&id, now)?,
        Action::Jobs {} | Action::StopJob { .. } => {}
    }
    let mine = listed()?;
    let repos: Vec<&String> = mine.iter().map(|(name, _)| name).collect();
    let shown: Vec<Value> = keys
        .keys()
        .into_iter()
        .filter(|(_, g, _)| reaches_git(g) && g.job.is_none())
        .map(|(id, g, last_used)| {
            let reaches = |rid: &[u8; 16]| g.reach.iter().any(|x| x.thing == thing(rid));
            let of: Vec<&String> = mine.iter().filter(|(_, rid)| rid.as_ref().is_some_and(&reaches)).map(|(n, _)| n).collect();
            // `reach` counts the ones that are gone too: a deploy key is for one
            json!({ "id": id, "name": g.name, "repos": of, "reach": g.reach.len(), "actions": g.actions, "made": g.made, "ends": g.ends, "lastUsed": last_used })
        })
        .collect();
    Ok(json!({
        "address": format!("http://{at}/{}/", owner.username()?),
        "repos": repos,
        "keys": shown,
        "made": made,
    }))
}

/// The one server, started if it is not; a lock drops it.
fn address<H: Holds>(held: &H, keys: Arc<Store>, port: u16) -> Result<std::net::SocketAddr, String> {
    let device = held.device();
    let sitting = device.sitting().ok_or("Commonty is locked")?;
    let mut slot = device.git_address();
    if let Some((up, _)) = slot.as_ref() {
        return Ok(*up);
    }
    let running: Running = listen(keys, Arc::new(Own(held.clone())), port)?;
    // a lock since then: nothing is served past it
    if device.sitting() != Some(sitting) {
        return Err("Commonty is locked".into());
    }
    Ok(slot.insert((running.address, Box::new(running))).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_asks_in_these_words_only() {
        let read = |s: &str| serde_json::from_str::<Action>(s);
        let key = r#"{"do":"key","name":"ci","repos":["a"],"write":true,"force":false,"delete":false}"#;
        assert!(matches!(read(key), Ok(Action::Key { write: true, force: false, .. })));
        assert!(read(r#"{"do":"secret","id":"x"}"#).is_err());
    }
}

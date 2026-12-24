//! Git for programs with a limited key (docs/design/git.md, Programs), on this
//! computer. The keys are this device's one store (buckets.rs); what checks
//! them and serves is `commonty_git_keys`; here is only how a request reaches
//! the account's repositories, and what the screens ask.

use crate::git::GitExt;
use commonty_app_device::buckets::{keys, Holds};
use commonty_accounts_limited::rules::{Grant, DEFAULT_LIFE};
use commonty_accounts_limited::store::{Made, Store};
use commonty_agent::proto::{Request, Risk};
use commonty_agent::server::Reply;
use commonty_git_keys::server::{serve as listen, Owner, Running};
use commonty_git_keys::{grant, thing, May};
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
    },
    Replace { id: String },
    Stop { id: String },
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

    fn copy(&self, repo: &str) -> Result<PathBuf, String> {
        Ok(self.local()?.bare(repo))
    }

    fn scratch(&self) -> Result<PathBuf, String> {
        let dir = self.0.device().dir.join("git").join("tmp");
        commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }
}

/// The repository an action takes the name from, if it does.
pub fn leaves(action: &commonty_git::app::Action) -> Option<&str> {
    use commonty_git::app::Action;
    match action {
        Action::Delete { repo } | Action::Rename { repo, .. } => Some(repo),
        _ => None,
    }
}

/// Stops every key that names `repo`: a key names a repository by its name, and
/// must not reach a later one of that name.
pub fn stop_for<H: Holds>(held: &H, repo: &str) -> Result<(), String> {
    held.device().unlocked_here()?;
    let thing = thing(repo);
    keys(held)?.stop_where(|g| g.reach.iter().any(|r| r.service == "repo" && r.thing == thing), now()?)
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
    if !keys.keys().iter().any(|(_, g, _)| reaches_git(g)) {
        return Ok(());
    }
    address(held, keys.clone(), port)?;
    keys.keep_used()
}

/// One thing a screen asks, answered with what it then shows.
pub fn act<H: Holds>(held: &H, port: u16, action: Action) -> Result<Value, String> {
    held.device().unlocked_here()?;
    let keys = keys(held)?;
    let at = address(held, keys.clone(), port)?;
    let now = now()?;
    let owner = Own(held.clone());
    let repos: Vec<String> = match owner.handle(Request::GitRepos, None, &mut |_| Ok(false))? {
        Reply::Json(v) => v.as_array().into_iter().flatten().filter_map(|c| c["name"].as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    // the one time a secret leaves: to the screen that asked for the key
    let mut made: Option<Made> = None;
    match action {
        Action::List {} => {}
        Action::Key { name, repos: chosen, write, force, delete } => {
            if chosen.is_empty() || !chosen.iter().all(|r| repos.contains(r)) {
                return Err("choose repositories of yours for the key".into());
            }
            made = Some(keys.make(grant(&name, &chosen, May { write, force, delete }, DEFAULT_LIFE, now), now)?);
        }
        Action::Replace { id } => made = Some(keys.replace(&id, now)?),
        Action::Stop { id } => keys.stop(&id, now)?,
    }
    let shown: Vec<Value> = keys
        .keys()
        .into_iter()
        .filter(|(_, g, _)| reaches_git(g))
        .map(|(id, g, last_used)| {
            let of: Vec<&String> = repos.iter().filter(|r| g.reach.iter().any(|x| x.thing == thing(r))).collect();
            json!({ "id": id, "name": g.name, "repos": of, "actions": g.actions, "ends": g.ends, "lastUsed": last_used })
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

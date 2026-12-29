//! Every key of the account (docs/design/limited-keys.md), made, listed,
//! replaced and stopped in one place whichever services it reaches, and git
//! for programs that hold one (docs/design/git.md, Programs), on this
//! computer. The keys are this device's one store (buckets.rs), which is below
//! Git, so the two meet here; what checks them and serves git is
//! `commonty_git_keys`.

use crate::beside::GitStorage;
use crate::git::GitExt;
use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::rules::{Grant, Part, DEFAULT_LIFE, MAX_LIFE, MAX_NAME, MAX_REACH};
use commonty_accounts_limited::store::Store;
use commonty_app_device::buckets::{at, keys, keys_changed, named, part, BucketMay, Holds, MOST_BYTES};
use commonty_app_device::device::Device;
use commonty_agent::proto::{Request, Risk};
use commonty_agent::server::Reply;
use commonty_git_keys::server::{serve as listen, Owner, Running};
use commonty_git_keys::{chosen, give_id, id_of, thing, May};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use commonty_git_keys::server::PORT;

/// What the screens ask of the account's keys, for every service in one list.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    List {},
    /// One key for buckets, repositories or both.
    Key {
        name: String,
        #[serde(default)]
        buckets: Option<Buckets>,
        #[serde(default)]
        repos: Option<Repos>,
        /// when it ends, in seconds since 1970; a month from now if not said
        #[serde(default)]
        ends: Option<u64>,
    },
    Replace { id: String },
    Stop { id: String },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Buckets {
    pub names: Vec<String>,
    /// Only the names that start so; empty is all.
    #[serde(default)]
    pub under: String,
    pub may: BucketMay,
    /// Replacing and deleting wait for a yes.
    #[serde(default)]
    pub asks: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Repos {
    pub names: Vec<String>,
    pub write: bool,
    pub force: bool,
    pub delete: bool,
    pub pulls: bool,
    pub releases: bool,
    pub packages: bool,
    pub workflows: bool,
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

const BUCKET: &str = "bucket";
const REPO: &str = "repo";

fn reaches(g: &Grant, service: &str) -> bool {
    g.reach.iter().any(|r| r.service == service)
}

/// Starts the address if it is not up and there is a key for it: the app
/// calls this while unlocked.
pub fn serve<H: Holds>(held: &H, port: u16) -> Result<(), String> {
    held.device().unlocked_here()?;
    let keys = keys(held)?;
    if !keys.keys().iter().any(|(_, g, _)| reaches(g, REPO)) {
        return Ok(());
    }
    address(held, keys.clone(), port)?;
    keys.keep_used()
}

/// One thing a screen asks, answered with every key. `s3` and `git`: the
/// ports the two addresses are at.
pub fn act<H: Holds>(held: &H, s3: u16, git: u16, action: Action) -> Result<Value, String> {
    let device = held.device();
    device.unlocked_here()?;
    let keys = keys(held)?;
    let now = now()?;
    // the one time a secret leaves: to the screen that asked for the key, with
    // where it is used
    let mut made: Option<Value> = None;
    match action {
        Action::List {} => {}
        Action::Key { name, buckets, repos, ends } => {
            let name = name.trim();
            if name.is_empty() || name.len() > MAX_NAME {
                return Err("give the key a name of up to 64 letters".into());
            }
            let life = match ends {
                None => DEFAULT_LIFE,
                Some(at) if at > now && at - now <= MAX_LIFE => at - now,
                Some(at) if at > now => return Err("a key lasts at most a year".into()),
                Some(_) => return Err("choose an end date in the future".into()),
            };
            let mut parts = Vec::new();
            if let Some(b) = buckets {
                parts.push(of_buckets(device, &b)?);
            }
            if let Some(r) = repos {
                parts.push(of_repos(device, &r)?);
            }
            if parts.is_empty() {
                return Err("choose what the key reaches".into());
            }
            let grant = Grant::of(name, parts, life, now);
            if grant.reach.len() > MAX_REACH {
                return Err(format!("a key reaches at most {MAX_REACH} buckets and repositories"));
            }
            // the addresses first: a key whose secret could not be shown is not made
            let mut at = addresses(held, &keys, s3, git, &grant)?;
            at["key"] = json!(keys.make(grant, now)?);
            made = Some(at);
        }
        Action::Replace { id } => {
            let grant = keys.keys().into_iter().find(|(k, ..)| *k == id).ok_or("that key is stopped already")?.1;
            let mut at = addresses(held, &keys, s3, git, &grant)?;
            at["key"] = json!(keys.replace(&id, now)?);
            made = Some(at);
            keys_changed(device);
        }
        Action::Stop { id } => {
            keys.stop(&id, now)?;
            keys_changed(device);
        }
    }
    let buckets = named(device)?;
    // not read just now: the keys are still shown, and can be stopped
    let repos = repositories(device).inspect_err(|e| eprintln!("git: repositories not read for the keys: {e}")).ok();
    let shown: Vec<Value> = keys.keys().into_iter().map(|(id, g, used)| shown(&id, &g, used, &buckets, repos.as_deref())).collect();
    Ok(json!({
        "buckets": buckets.keys().collect::<Vec<_>>(),
        "repos": repos.iter().flatten().map(|(name, _)| name).collect::<Vec<_>>(),
        "keys": shown,
        "made": made,
    }))
}

// a repository's name, and its id if it has one
type Named = (String, Option<[u8; 16]>);

// the repositories: what this device has of them, waiting for no sync
fn repositories(device: &Device) -> Result<Vec<Named>, String> {
    device.git_beside(|c| Ok(commonty_git::repo::list(c).into_iter().map(|m| (m.repo, m.rid)).collect()))
}

fn of_buckets(device: &Device, b: &Buckets) -> Result<Part, String> {
    let mine = named(device)?;
    let things: Option<Vec<_>> = b.names.iter().map(|n| mine.get(n).copied()).collect();
    match things {
        Some(t) if !t.is_empty() => Ok(part(&t, &b.under, b.may, b.asks, MOST_BYTES)),
        _ => Err("choose buckets of yours for the key".into()),
    }
}

fn of_repos(device: &Device, r: &Repos) -> Result<Part, String> {
    let mine = repositories(device)?;
    let dir = device.dir.join("git");
    let mut ids = Vec::new();
    for name in &r.names {
        let (_, id) = mine.iter().find(|(n, _)| n == name).ok_or("choose repositories of yours for the key")?;
        ids.push(match id {
            Some(id) => *id,
            None => {
                device.order_ready();
                device.git_ahead(name, true);
                device.git_change(|c| give_id(c, &dir, name))?
            }
        });
    }
    if ids.is_empty() {
        return Err("choose repositories of yours for the key".into());
    }
    let Repos { write, force, delete, pulls, releases, packages, workflows, .. } = *r;
    Ok(chosen(&ids, May { write, force, delete, pulls, releases, packages, workflows }))
}

// where a key of this grant is used: only what it reaches is started
fn addresses<H: Holds>(held: &H, keys: &Arc<Store>, s3: u16, git: u16, grant: &Grant) -> Result<Value, String> {
    let s3 = if reaches(grant, BUCKET) { Some(at(held, s3)?) } else { None };
    let git = match reaches(grant, REPO) {
        true => Some(format!("http://{}/{}/", address(held, keys.clone(), git)?, Own(held.clone()).username()?)),
        false => None,
    };
    Ok(json!({ "s3": s3, "git": git }))
}

// a key as the list shows it: each service's part with the names of what it
// reaches; `reach` counts the ones that are gone too
fn shown(id: &str, g: &Grant, used: Option<u64>, buckets: &BTreeMap<String, [u8; 32]>, repos: Option<&[Named]>) -> Value {
    let of = |service: &str| {
        let reach: Vec<_> = g.reach.iter().filter(|r| r.service == service).collect();
        let actions: Vec<&String> = g.actions.iter().filter(|a| a.split('.').next() == Some(service)).collect();
        (!reach.is_empty()).then(|| {
            json!({ "reach": reach.len(), "actions": actions, "under": reach[0].parts,
                "asks": reach.iter().any(|r| r.level.unwrap_or(g.level) != Level::All) })
        })
    };
    let mut in_buckets = of(BUCKET);
    if let Some(b) = &mut in_buckets {
        b["names"] = json!(buckets.iter().filter(|(_, t)| g.names(BUCKET, t)).map(|(n, _)| n).collect::<Vec<_>>());
    }
    let mut in_repos = of(REPO);
    if let Some(r) = &mut in_repos {
        r["names"] = json!(repos.map(|all| {
            all.iter().filter(|(_, rid)| rid.as_ref().is_some_and(|rid| g.names(REPO, &thing(rid)))).map(|(n, _)| n).collect::<Vec<_>>()
        }));
    }
    json!({ "id": id, "name": g.name, "made": g.made, "ends": g.ends, "lastUsed": used, "buckets": in_buckets, "repos": in_repos })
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
        let key = r#"{"do":"key","name":"ci","buckets":{"names":["docs"],"may":"add"},"repos":{"names":["a"],"write":true}}"#;
        assert!(matches!(read(key), Ok(Action::Key { buckets: Some(Buckets { may: BucketMay::Add, asks: false, .. }), repos: Some(Repos { write: true, force: false, .. }), .. })));
        // a word it does not know is refused, not left out of what was asked for
        assert!(read(r#"{"do":"key","name":"ci","repos":{"names":["a"],"admin":true}}"#).is_err());
        assert!(read(r#"{"do":"key","name":"ci","mail":{"names":["a"]}}"#).is_err());
        assert!(read(r#"{"do":"secret","id":"x"}"#).is_err());
    }
}

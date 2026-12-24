//! A CI job's token (docs/design/git.md, Job tokens): a limited key in this
//! device's one store, made when the job is sent, and what the job asked of
//! its repository carried out when its results are taken in.

use crate::buckets::keys_of;
use crate::device::{now, Device};
use commonty_accounts_limited::rules::Grant;
use commonty_git::asks::Need;
use commonty_git::dispatch::JobSpec;
use commonty_git::limited::{give_id, id_of, job_grant, may, part, thing, Job};
use commonty_accounts_limited::services::{Actions, Repository};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// The token of a job that is out: its key, and the secret the job was given,
/// kept to take it out of whatever comes back
#[derive(Serialize, Deserialize, Clone)]
pub struct Token {
    pub id: String,
    pub secret: String,
}

impl Device {
    // the key's grant as the rules give it now
    fn job_rules(&self, local: &commonty_git::app::Local, spec: &JobSpec, life: u64) -> Result<Option<Grant>, String> {
        self.with_client_mut(|c| {
            let Some(permissions) = commonty_git::jobtoken::permissions(c, local, spec)? else { return Ok(None) };
            // its id, given now if it had none
            let rid = give_id(c, &local.dir, &spec.repo)?;
            let branch = part(spec.context.github["ref"].as_str().unwrap_or(&spec.branch)).to_string();
            Ok(job_grant(&Job {
                name: &format!("{}: {}", spec.repo, spec.name.as_deref().unwrap_or(&spec.job_name)),
                run: spec.run_key.as_deref().unwrap_or(&spec.job),
                rid,
                branch: &branch,
                permissions,
                // it is sent only as its environment's rules say
                deploys: spec.environment.is_some(),
                life,
                now: now(),
            }))
        })
    }

    /// A token for a job about to be sent, when its permissions ask for one
    pub fn job_token(&self, local: &commonty_git::app::Local, spec: &JobSpec, life: u64) -> Result<Option<(Token, Zeroizing<String>)>, String> {
        let Some(grant) = self.job_rules(local, spec, life)? else { return Ok(None) };
        let made = keys_of(self)?.make(grant, now())?;
        let secret = Zeroizing::new(made.secret.clone());
        Ok(Some((Token { id: made.id, secret: made.secret }, secret)))
    }

    /// A job that is no longer out: its token stops
    pub fn stop_token(&self, token: &Option<Token>) -> Result<(), String> {
        let Some(token) = token else { return Ok(()) };
        let keys = keys_of(self)?;
        if keys.keys().iter().any(|(id, ..)| id == &token.id) {
            keys.stop(&token.id, now())?;
        }
        Ok(())
    }

    /// What the job asked for, as far as its token and the rules as they are
    /// now both allow; what failed, a line each
    pub fn job_asks(&self, spec: &JobSpec, job: &str, token: &Option<Token>, passed: bool, artifacts: &[u8]) -> Result<Vec<String>, String> {
        let asked = commonty_git::asks::read(artifacts);
        if asked.asks.is_empty() {
            return Ok(Vec::new());
        }
        let Some(token) = token else { return Ok(vec!["the job has no token, so nothing it asked for was done".into()]) };
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        let mut local = crate::gitlocal::local(self, &self.dir.join("git"), &me);
        // a new issue or pull request takes its number as the window's does
        if let (Ok(users), Ok(account)) = (self.users(), self.account_key()) {
            let device = self.with_client_mut(|c| Ok(c.device_key()))?;
            let counter = crate::gitlocal::Counter { users, account, device };
            let names_key = local.names_key;
            local = local.with_counter(std::sync::Arc::new(counter), names_key);
        }
        let keys = keys_of(self)?;
        let rules = self.job_rules(&local, spec, 1)?;
        let taken = commonty_git::asks::Job { id: job, repo: &spec.repo, passed, token: &token.secret, now: now() };
        self.with_client_mut(|c| {
            commonty_git::asks::carry(c, &local, &taken, &asked, &|c, need| {
                let (action, part) = match need {
                    Need::Push(branch) => (Repository::Push, branch.as_str()),
                    Need::Comment => (Repository::Comment, ""),
                    Need::OpenPull(from) => (Repository::OpenPull, from.as_str()),
                    Need::Edit => (Repository::Edit, ""),
                    Need::Release => (Repository::Release, ""),
                };
                let rid = id_of(c, &spec.repo).ok_or("no such repository")?;
                let id = action.def().id;
                if !rules.as_ref().is_some_and(|g| g.actions.iter().any(|a| a == id)) {
                    return Err("the job's permissions do not allow this".into());
                }
                may(&keys, &token.id, thing(&rid), action, part, 0, now()).map(|_| ()).ok_or_else(|| "the job's token does not allow this, or it was stopped".into())
            })
        })
    }
}

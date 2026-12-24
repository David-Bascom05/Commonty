//! A CI job's token (docs/design/git.md, Job tokens): a limited key in this
//! device's one store, made when the job is sent, and what the job asked of
//! its repository carried out when its results are taken in.

use commonty_app_device::buckets::keys_of;
use commonty_app_device::device::{now, Device};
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

/// What this adds to the device
pub trait JobTokens {
    /// A token for a job about to be sent, when its permissions ask for one
    fn job_token(&self, local: &commonty_git::app::Local, spec: &JobSpec, life: u64) -> Result<Option<(Token, Zeroizing<String>)>, String>;
    /// A job that is no longer out: its token stops
    fn stop_token(&self, token: &Option<Token>) -> Result<(), String>;
    /// What the job asked for, as far as its token and the rules as they are
    /// now both allow; what failed, a line each
    fn job_asks(&self, spec: &JobSpec, job: &str, token: &Option<Token>, passed: bool, artifacts: &[u8]) -> Result<Vec<String>, String>;
}

// the key's grant as the rules give it now
fn job_rules(device: &Device, local: &commonty_git::app::Local, spec: &JobSpec, life: u64) -> Result<Option<Grant>, String> {
        device.by("git").with_client_mut(|c| {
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

impl JobTokens for Device {
    fn job_token(&self, local: &commonty_git::app::Local, spec: &JobSpec, life: u64) -> Result<Option<(Token, Zeroizing<String>)>, String> {
        let Some(grant) = job_rules(self, local, spec, life)? else { return Ok(None) };
        let made = keys_of(self)?.make(grant, now())?;
        let secret = Zeroizing::new(made.secret.clone());
        Ok(Some((Token { id: made.id, secret: made.secret }, secret)))
    }

    fn stop_token(&self, token: &Option<Token>) -> Result<(), String> {
        let Some(token) = token else { return Ok(()) };
        let keys = keys_of(self)?;
        if keys.keys().iter().any(|(id, ..)| id == &token.id) {
            keys.stop(&token.id, now())?;
        }
        Ok(())
    }

    fn job_asks(&self, spec: &JobSpec, job: &str, token: &Option<Token>, passed: bool, artifacts: &[u8]) -> Result<Vec<String>, String> {
        let asked = commonty_git::asks::read(artifacts);
        if asked.asks.is_empty() {
            return Ok(Vec::new());
        }
        let Some(token) = token else { return Ok(vec!["the job has no token, so nothing it asked for was done".into()]) };
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        let mut local = crate::local::local(self, &self.dir.join("git"), &me);
        local.names_key = commonty_app_device::signin::Config::from_fleet().names_key;
        // a new issue or pull request takes its number as the window's does
        let local = crate::local::counted(self, local);
        let keys = keys_of(self)?;
        let rules = job_rules(self, &local, spec, 1)?;
        let taken = commonty_git::asks::Job { id: job, repo: &spec.repo, passed, token: &token.secret, now: now() };
        self.by("git").with_client_mut(|c| {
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

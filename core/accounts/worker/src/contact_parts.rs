//! The users Worker's part of the keys to what a recovery contact may one day
//! open (docs/design/recovery-contacts.md, The parts of the key): 32 random
//! bytes for an account and app, put by the person's device at every change of
//! key and given to the contact only while the log says open. One row each,
//! the older part overwritten. Alone it opens nothing.
use crate::recovery_contacts::Proof;
use crate::service::{Failure, Reply, State, Writes};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_core::signin::{self, SignInRefused};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const PREFIX: &str = "cw:";
/// apps are ours, and few
pub const MOST_APPS: usize = 32;
// how far a request's time may be from now
const NEAR: u64 = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// the naming it was made for, and the key's number, which only rises
    naming: u64,
    number: u64,
    /// none: the app is out
    part: Option<String>,
}

#[derive(Default)]
pub struct Parts(BTreeMap<(Key, String), Part>);

/// An app's name as its switch has it.
pub fn app_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

const PUT: &[u8] = b"commonty-accounts-contact-part-put/v1\0";
const TAKE: &[u8] = b"commonty-accounts-contact-part-take/v1\0";

/// A part to put, or none to take the app out.
#[derive(Clone, Copy, Debug)]
pub struct Putting<'a> {
    pub account: Key,
    pub app: &'a str,
    pub naming: u64,
    pub number: u64,
    pub part: Option<Key>,
    pub at: u64,
}

/// What the person's device signs to put it.
pub fn put_bytes(fleet: &Key, by: &Key, p: &Putting) -> Vec<u8> {
    let mut b = PUT.to_vec();
    for k in [fleet, &p.account, by] {
        b.extend_from_slice(k);
    }
    b.extend_from_slice(&(p.app.len() as u64).to_be_bytes());
    b.extend_from_slice(p.app.as_bytes());
    for n in [p.naming, p.number, p.at] {
        b.extend_from_slice(&n.to_be_bytes());
    }
    b.push(p.part.is_some() as u8);
    b.extend_from_slice(&p.part.unwrap_or_default());
    b
}

/// What the contact's key signs, and one of their devices (recovery_contacts::
/// proof_bytes), to take a part: of this Worker, now.
pub fn take_bytes(fleet: &Key, account: &Key, app: &str, naming: u64, at: u64) -> Vec<u8> {
    let mut b = TAKE.to_vec();
    b.extend_from_slice(fleet);
    b.extend_from_slice(account);
    b.extend_from_slice(&(app.len() as u64).to_be_bytes());
    b.extend_from_slice(app.as_bytes());
    b.extend_from_slice(&naming.to_be_bytes());
    b.extend_from_slice(&at.to_be_bytes());
    b
}

fn row(account: &Key, app: &str) -> String {
    format!("{PREFIX}{}:{app}", hex::encode(account))
}

fn key(s: &str) -> Result<Key, Failure> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s, &mut k).map_err(|_| refused("malformed"))?;
    Ok(k)
}

fn signature(s: &str) -> Result<[u8; 64], Failure> {
    let mut k = [0u8; 64];
    hex::decode_to_slice(s, &mut k).map_err(|_| refused("malformed"))?;
    Ok(k)
}

fn refused(why: &str) -> Failure {
    Failure::Access(format!("contact part: {why}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    account: String,
    by: String,
    app: String,
    naming: u64,
    number: u64,
    part: Option<String>,
    at: u64,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Take {
    account: String,
    app: String,
    naming: u64,
    at: u64,
    // by the key the contact accepted with
    signature: String,
    proof: Proof,
}

impl Parts {
    /// A stored row, when the service starts.
    pub fn restore_one(&mut self, k: &str, v: &str) -> Option<bool> {
        let Some((account, app)) = k.strip_prefix(PREFIX).and_then(|k| k.split_once(':')) else { return Some(false) };
        self.0.insert((key(account).ok()?, app.to_string()), serde_json::from_str(v).ok()?);
        Some(true)
    }

    /// POST /v1/contacts/part: a part put by a way of the account that may
    /// grant; with none, the app is out.
    pub fn put(&mut self, state: &State, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Put = serde_json::from_slice(body).map_err(|_| refused("malformed"))?;
        let (account, by) = (key(&r.account)?, key(&r.by)?);
        let part = r.part.as_deref().map(key).transpose()?;
        if !app_name(&r.app) {
            return Err(refused("no app"));
        }
        if !crate::wire::ed_ok(&by, &put_bytes(&state.fleet, &by, &Putting { account, app: &r.app, naming: r.naming, number: r.number, part, at: r.at }), &signature(&r.signature)?) {
            return Err(Failure::BadSignature);
        }
        if r.at.abs_diff(now) > NEAR {
            return Err(Failure::SignIn(SignInRefused::Replayed));
        }
        let i = signin::find(&state.signin, &account).ok_or(Failure::SignIn(SignInRefused::NotRegistered))?;
        if !signin::speaks(&state.signin.accounts[i], &by) {
            return Err(Failure::SignIn(SignInRefused::NotSpeaker));
        }
        signin::may_in(&state.signin, &account, &[], &by, signin::Power::Grant).map_err(Failure::SignIn)?;
        // a closed account's own devices still take things out
        if !state.access(&account, if part.is_some() { Purpose::ContentWrite } else { Purpose::CredentialMaintenance }, now) {
            return Err(refused("the account is banned or closed"));
        }
        if state.contact(&account).named.map(|d| d.m) != Some(r.naming) {
            return Err(refused("NotNamed"));
        }
        let at = (account, r.app.clone());
        if let Some(old) = self.0.get(&at).filter(|old| old.naming == r.naming) {
            // the same again is the same answer: the reply was lost
            if r.number == old.number && part.map(hex::encode) == old.part {
                return Ok(Reply::json(json!({ "ok": true, "number": r.number })));
            }
            if r.number <= old.number {
                let mut reply = Reply::error(409, "contact part: Revision");
                reply.body = json!({ "error": "contact part: Revision", "number": old.number }).to_string();
                return Ok(reply);
            }
        } else if self.0.keys().filter(|(a, _)| *a == account).count() >= MOST_APPS {
            return Err(refused("too many apps"));
        }
        let p = Part { naming: r.naming, number: r.number, part: part.map(hex::encode) };
        let mut reply = Reply::json(json!({ "ok": true, "number": r.number }));
        reply.writes.put.insert(row(&account, &r.app), serde_json::to_string(&p).unwrap_or_default());
        self.0.insert(at, p);
        Ok(reply)
    }

    /// POST /v1/contacts/part/take: the part, to the contact, while the log
    /// says open.
    pub fn take(&self, state: &State, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let r: Take = serde_json::from_slice(body).map_err(|_| refused("malformed"))?;
        let account = key(&r.account)?;
        let d = state.contact(&account).named.filter(|d| d.m == r.naming).ok_or_else(|| refused("NotNamed"))?;
        let contact = d.contact().ok_or_else(|| refused("NotNamed"))?;
        let msg = take_bytes(&state.fleet, &account, &r.app, r.naming, r.at);
        if !crate::wire::ed_ok(&contact, &msg, &signature(&r.signature)?) {
            return Err(Failure::BadSignature);
        }
        if r.at.abs_diff(now) > NEAR {
            return Err(Failure::SignIn(SignInRefused::Replayed));
        }
        state.is_contact(&account, &d, &r.proof, &msg, now)?;
        if d.opened().is_none() {
            return Err(refused("NotOpen"));
        }
        if !state.access(&account, Purpose::ReadExisting, now) {
            return Err(refused("the account is banned or gone"));
        }
        let p = self.0.get(&(account, r.app)).filter(|p| p.naming == r.naming);
        match p.and_then(|p| p.part.as_ref().map(|x| (p.number, x))) {
            Some((number, part)) => Ok(Reply::json(json!({ "number": number, "part": part }))),
            None => Ok(Reply::error(404, "nothing of this app")),
        }
    }

    /// The parts of namings that are over go, with the account or the contact.
    pub fn prune(&mut self, state: &State, w: &mut Writes) {
        self.0.retain(|(account, app), p| {
            let stays = state.contact(account).named.map(|d| d.m) == Some(p.naming);
            if !stays {
                w.put.remove(&row(account, app));
                w.delete.push(row(account, app));
            }
            stays
        });
    }
}

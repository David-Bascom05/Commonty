// The number counter for Git issues and pull requests (docs/design/git.md,
// Numbers). A repository is known here only by an opaque 16-byte id, and a
// request carries only the hash of the record it is for: the counter learns
// no title, no text, not even which repository. It gives each id's numbers
// one after another and signs each, with the record's hash, under the
// names key; readers take a number only with that signature, and show a
// number two records claim as given twice (commonty-git-core collab.rs).
//
// The last number of each id is stored under `~g:<id>`, read when first
// asked for (a cold start loads nothing of it). Asking takes a device of a
// member account that may still write, at most RATE numbers an hour.

use crate::service::{Failure, Reply, Service, Writes};
use crate::wire::{hex32, Malformed};
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_core::signin::{self, DEVICE};
use ed25519_dalek::Signer;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

pub const PREFIX: &str = "~g:";
pub const REQUEST_CONTEXT: &[u8] = b"commonty git number request v1\0";
// numbers an account may take an hour, across all repositories
pub const RATE: u32 = 120;
// how far a request's time may be from the Worker's
pub const SKEW: u64 = 300;

#[derive(Default, Debug)]
pub struct Numbers {
    // last number given, by repository id; absent until read from storage
    last: BTreeMap<[u8; 16], u64>,
    // read and found absent: none given yet
    read: BTreeMap<[u8; 16], bool>,
    // (hour, count) per account; not stored: a cold start forgets it
    rate: BTreeMap<[u8; 32], (u64, u32)>,
}

impl Numbers {
    pub fn supply(&mut self, key: &str, value: Option<String>) {
        let Some(id) = key.strip_prefix(PREFIX).and_then(rid) else { return };
        if let Some(n) = value.and_then(|v| v.parse::<u64>().ok()) {
            self.last.insert(id, n);
        }
        self.read.insert(id, true);
    }
}

fn rid(s: &str) -> Option<[u8; 16]> {
    let mut b = [0u8; 16];
    (s.len() == 32 && !s.bytes().any(|c| c.is_ascii_uppercase())).then_some(())?;
    hex::decode_to_slice(s, &mut b).ok()?;
    Some(b)
}

// what a device signs to ask for a number
pub fn request_bytes(rid: &[u8; 16], subject: &[u8; 32], account: &[u8; 32], time: u64) -> Vec<u8> {
    let mut m = REQUEST_CONTEXT.to_vec();
    m.extend_from_slice(rid);
    m.extend_from_slice(subject);
    m.extend_from_slice(account);
    m.extend_from_slice(&time.to_be_bytes());
    m
}

#[derive(Deserialize)]
struct Ask {
    rid: String,
    subject: String,
    account: String,
    by: String,
    time: u64,
    signature: String,
}

impl Service {
    // POST /v1/git/number {rid, subject, account, by, time, signature}:
    // {number, ticket}, the ticket the names key's signature over
    // commonty_accounts_order::number_message(rid, number, subject)
    pub fn git_number(&mut self, body: &[u8], now: u64) -> Reply {
        match self.git_number_inner(body, now) {
            Ok(r) => r,
            Err(f) => Reply::error(f.status(), &f.message()),
        }
    }

    fn git_number_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let bad = || Failure::Malformed(Malformed::Json);
        let a: Ask = serde_json::from_slice(body).map_err(|_| bad())?;
        let id = rid(&a.rid).ok_or_else(bad)?;
        let subject = hex32(&a.subject).map_err(Failure::Malformed)?;
        let account = hex32(&a.account).map_err(Failure::Malformed)?;
        let by = hex32(&a.by).map_err(Failure::Malformed)?;
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&a.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        if a.time.abs_diff(now) > SKEW {
            return Ok(Reply::error(400, "the device's clock is more than five minutes from the Worker's"));
        }
        if !crate::wire::ed_ok(&by, &request_bytes(&id, &subject, &account, a.time), &sig) {
            return Err(Failure::BadSignature);
        }
        let st = self.state();
        if !st.access(&account, Purpose::ContentWrite, now) {
            return Err(Failure::Access("not a member that may write".into()));
        }
        let Some(i) = signin::find(&st.signin, &account) else {
            return Err(Failure::SignIn(signin::SignInRefused::NotRegistered));
        };
        if !st.signin.accounts[i].ways.iter().any(|w| w.key == by && w.kind == DEVICE) {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        self.permits(st, &account, &by, signin::Power::Use)?;
        // the names key: the mail side's, or set alone (a local service)
        let Some(names) = self.mail.as_ref().map(|m| m.names.clone()).or_else(|| self.access.attester.clone()) else {
            return Ok(Reply::error(503, "no names key"));
        };
        let key = format!("{PREFIX}{}", a.rid);
        if !self.numbers.read.contains_key(&id) {
            let mut r = Reply::error(503, "reading");
            r.need.push(key);
            return Ok(r);
        }
        let hour = now / 3600;
        let (h, used) = self.numbers.rate.get(&account).copied().unwrap_or((hour, 0));
        let used = if h == hour { used } else { 0 };
        if used >= RATE {
            return Ok(Reply::error(429, "too many issues and pull requests this hour: try again later"));
        }
        let n = self.numbers.last.get(&id).copied().unwrap_or(0) + 1;
        let ticket = names.sign(&commonty_accounts_order::number_message(&id, n, &subject));
        self.numbers.last.insert(id, n);
        self.numbers.rate.insert(account, (hour, used + 1));
        let mut w = Writes::default();
        w.put.insert(key, n.to_string());
        let mut r = Reply::json(json!({ "number": n, "ticket": hex::encode(ticket.to_bytes()) }));
        r.writes = w;
        Ok(r)
    }

    // GET /v1/git/number/<rid>: {last}, the last number given (0 for none),
    // so a reader can tell numbers it holds no record of
    pub fn git_last(&mut self, id: &str) -> Reply {
        let Some(r) = rid(id) else { return Reply::error(400, "a repository id is 32 hex digits") };
        if !self.numbers.read.contains_key(&r) {
            let mut rep = Reply::error(503, "reading");
            rep.need.push(format!("{PREFIX}{id}"));
            return rep;
        }
        Reply::json(json!({ "last": self.numbers.last.get(&r).copied().unwrap_or(0) }))
    }
}

#[cfg(test)]
mod reading {
    use super::*;

    // a repository's numbers are read from storage before they are said
    #[test]
    fn the_last_number_waits_for_the_read() {
        let mut s = Service::new([6; 32], vec![]);
        let id = "0".repeat(32);
        let asked = s.git_last(&id);
        assert_eq!((asked.status, asked.need.len()), (503, 1));
        s.numbers.read.insert(rid(&id).expect("an id"), Default::default());
        assert_eq!(s.git_last(&id).status, 200);
    }
}

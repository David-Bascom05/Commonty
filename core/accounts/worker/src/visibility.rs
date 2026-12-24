// The order of Git repository records (docs/design/git.md, Public and
// private): one chain per repository of an account, kept as its current
// head, each place signed with the names key. A repository is known here
// only by an opaque hash of its owner and name, a record only by its number,
// its id and whether it says public. A device writes in the clear only when
// the head, read with a fresh nonce, says public and is the newest record it
// holds (commonty_git_core::visibility), so one box away never stops a public
// push and a device that missed the repository going private publishes
// nothing.
//
// Heads are stored under `~v:<account>:<repo>` and an account's "every
// repository ordered" under `~vm:<account>`, read when first asked for (a
// cold start loads nothing of them). Only a device of the account orders or
// reads.

use crate::service::{Failure, Reply, Service, Writes};
use crate::wire::{hex32, Malformed};
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_core::signin::{self, DEVICE};
pub use commonty_git_core::visibility as rule;
use rule::{Head, Refused};
use ed25519_dalek::Signer;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const PREFIX: &str = "~v:";
pub const MIGRATED: &str = "~vm:";
// how far a request's time may be from the Worker's
pub const SKEW: u64 = 300;
// records an account may order an hour, across its repositories, far
// above any person's use
pub const RATE: u32 = 600;

type Key = [u8; 32];

// a head as stored and sent, hex
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HeadJson {
    pub index: u64,
    pub seq: u64,
    pub meta: String,
    pub public: bool,
    pub prev: String,
    // the names key's signature over its place (rule::place_bytes)
    pub attest: String,
}

impl HeadJson {
    pub fn head(&self) -> Option<Head> {
        Some(Head { index: self.index, seq: self.seq, meta: hex32(&self.meta).ok()?, public: self.public, prev: hex32(&self.prev).ok()? })
    }
}

#[derive(Default, Debug)]
pub struct Visibility {
    heads: BTreeMap<(Key, Key), Option<HeadJson>>,
    migrated: BTreeMap<Key, bool>,
    rate: BTreeMap<Key, (u64, u32)>,
}

fn head_key(account: &Key, repo: &Key) -> String {
    format!("{PREFIX}{}:{}", hex::encode(account), hex::encode(repo))
}

fn migrated_key(account: &Key) -> String {
    format!("{MIGRATED}{}", hex::encode(account))
}

// the hash of a place, which the next place names as the one before it
pub fn place_hash(fleet: &Key, account: &Key, repo: &Key, h: &Head) -> Key {
    Sha256::digest(rule::place_bytes(fleet, account, repo, h)).into()
}

impl Visibility {
    // an expired account's rows, from memory (closing.rs; the caller deletes
    // them from storage)
    pub fn forget(&mut self, account: &Key) {
        self.heads.retain(|(a, _), _| a != account);
        self.migrated.remove(account);
        self.rate.remove(account);
    }

    pub fn supply(&mut self, key: &str, value: Option<String>) {
        if let Some(rest) = key.strip_prefix(PREFIX) {
            let Some((a, r)) = rest.split_once(':') else { return };
            let (Ok(a), Ok(r)) = (hex32(a), hex32(r)) else { return };
            let head = value.and_then(|v| serde_json::from_str::<HeadJson>(&v).ok());
            self.heads.insert((a, r), head);
        } else if let Some(a) = key.strip_prefix(MIGRATED) {
            if let Ok(a) = hex32(a) {
                self.migrated.insert(a, value.is_some());
            }
        }
    }
}

#[derive(Deserialize)]
struct Order {
    account: String,
    by: String,
    repo: String,
    seq: u64,
    meta: String,
    public: bool,
    time: u64,
    signature: String,
}

#[derive(Deserialize)]
struct Read {
    account: String,
    by: String,
    repo: String,
    nonce: String,
    time: u64,
    signature: String,
}

#[derive(Deserialize)]
struct Migrated {
    account: String,
    by: String,
    time: u64,
    signature: String,
}

fn sig64(s: &str) -> Result<[u8; 64], Failure> {
    let mut sig = [0u8; 64];
    hex::decode_to_slice(s, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
    Ok(sig)
}

fn answer(r: Result<Reply, Failure>) -> Reply {
    r.unwrap_or_else(|f| Reply::error(f.status(), &f.message()))
}

impl Service {
    // a device of the account, its signature over `bytes` checked, at a time
    // near the Worker's; `write` also needs an account that may still write
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn visibility_speaker(&self, account: &Key, by: &Key, bytes: &[u8], sig: &[u8; 64], time: u64, now: u64, write: bool) -> Result<Option<Reply>, Failure> {
        if time.abs_diff(now) > SKEW {
            return Ok(Some(Reply::error(400, "the device's clock is more than five minutes from the Worker's")));
        }
        if !crate::wire::ed_ok(by, bytes, sig) {
            return Err(Failure::BadSignature);
        }
        let st = self.state();
        if write && !st.access(account, Purpose::ContentWrite, now) {
            return Err(Failure::Access("not a member that may write".into()));
        }
        let Some(i) = signin::find(&st.signin, account) else {
            return Err(Failure::SignIn(signin::SignInRefused::NotRegistered));
        };
        if !st.signin.accounts[i].ways.iter().any(|w| w.key == *by && w.kind == DEVICE) {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        self.permits(st, account, by, signin::Power::Use)?;
        Ok(None)
    }

    pub(crate) fn names_signer(&self) -> Option<ed25519_dalek::SigningKey> {
        self.mail.as_ref().map(|m| m.names.clone()).or_else(|| self.access.attester.clone())
    }

    // the stored values a request needs, or None when all are in memory
    fn visibility_needs(&self, account: &Key, repo: Option<&Key>) -> Option<Reply> {
        let mut need = Vec::new();
        if let Some(r) = repo {
            if !self.visibility.heads.contains_key(&(*account, *r)) {
                need.push(head_key(account, r));
            }
        }
        if !self.visibility.migrated.contains_key(account) {
            need.push(migrated_key(account));
        }
        if need.is_empty() {
            return None;
        }
        let mut r = Reply::error(503, "reading");
        r.need = need;
        Some(r)
    }

    // POST /v1/git/visibility {account, by, repo, seq, meta, public, time,
    // signature}: the record ordered as the repository's next, answered as
    // its head; 409 with the head when the chain is past it
    pub fn git_visibility(&mut self, body: &[u8], now: u64) -> Reply {
        answer(self.git_visibility_inner(body, now))
    }

    fn git_visibility_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let o: Order = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&o.account).map_err(Failure::Malformed)?;
        let by = hex32(&o.by).map_err(Failure::Malformed)?;
        let repo = hex32(&o.repo).map_err(Failure::Malformed)?;
        let meta = hex32(&o.meta).map_err(Failure::Malformed)?;
        let sig = sig64(&o.signature)?;
        let fleet = self.owner();
        let bytes = rule::order_bytes(&fleet, &account, &repo, o.seq, &meta, o.public, o.time);
        if let Some(r) = self.visibility_speaker(&account, &by, &bytes, &sig, o.time, now, true)? {
            return Ok(r);
        }
        let Some(names) = self.names_signer() else {
            return Ok(Reply::error(503, "no names key"));
        };
        if let Some(r) = self.visibility_needs(&account, Some(&repo)) {
            return Ok(r);
        }
        let current = self.visibility.heads.get(&(account, repo)).cloned().flatten();
        let head = current.as_ref().and_then(HeadJson::head);
        if current.is_some() && head.is_none() {
            return Err(Failure::Corrupt(0));
        }
        let prev = head.as_ref().map(|h| place_hash(&fleet, &account, &repo, h)).unwrap_or([0; 32]);
        let next = match rule::next(head.as_ref(), o.seq, &meta, o.public, &prev) {
            Ok(h) => h,
            Err(Refused::Behind) => {
                let mut r = Reply::error(409, "a newer record of this repository is ordered: sync and try again");
                r.body = json!({ "error": "a newer record of this repository is ordered: sync and try again", "head": current }).to_string();
                return Ok(r);
            }
            Err(_) => return Err(Failure::Malformed(Malformed::Json)),
        };
        // a retry answers what is there, unchanged and uncounted
        if head.as_ref() == Some(&next) {
            return Ok(Reply::json(json!({ "head": current })));
        }
        let hour = now / 3600;
        let (h, used) = self.visibility.rate.get(&account).copied().unwrap_or((hour, 0));
        let used = if h == hour { used } else { 0 };
        if used >= RATE {
            return Ok(Reply::error(429, "too many repository changes this hour: try again later"));
        }
        let attest = names.sign(&rule::place_bytes(&fleet, &account, &repo, &next));
        let stored = HeadJson {
            index: next.index,
            seq: next.seq,
            meta: hex::encode(next.meta),
            public: next.public,
            prev: hex::encode(next.prev),
            attest: hex::encode(attest.to_bytes()),
        };
        self.visibility.heads.insert((account, repo), Some(stored.clone()));
        self.visibility.rate.insert(account, (hour, used + 1));
        let mut w = Writes::default();
        w.put.insert(head_key(&account, &repo), serde_json::to_string(&stored).map_err(|_| Failure::Malformed(Malformed::Json))?);
        let mut r = Reply::json(json!({ "head": stored }));
        r.writes = w;
        Ok(r)
    }

    // POST /v1/git/visibility/read {account, by, repo, nonce, time,
    // signature}: {head, migrated, nonce, at, signature}, the names key's
    // signature over all of it (rule::view_bytes), so an answer is fresh
    pub fn git_visibility_read(&mut self, body: &[u8], now: u64) -> Reply {
        answer(self.git_visibility_read_inner(body, now))
    }

    fn git_visibility_read_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let q: Read = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&q.account).map_err(Failure::Malformed)?;
        let by = hex32(&q.by).map_err(Failure::Malformed)?;
        let repo = hex32(&q.repo).map_err(Failure::Malformed)?;
        let nonce = hex32(&q.nonce).map_err(Failure::Malformed)?;
        let sig = sig64(&q.signature)?;
        let fleet = self.owner();
        let bytes = rule::read_bytes(&fleet, &account, &repo, &nonce, q.time);
        if let Some(r) = self.visibility_speaker(&account, &by, &bytes, &sig, q.time, now, false)? {
            return Ok(r);
        }
        let Some(names) = self.names_signer() else {
            return Ok(Reply::error(503, "no names key"));
        };
        if let Some(r) = self.visibility_needs(&account, Some(&repo)) {
            return Ok(r);
        }
        let current = self.visibility.heads.get(&(account, repo)).cloned().flatten();
        let head = current.as_ref().and_then(HeadJson::head);
        let migrated = self.visibility.migrated.get(&account).copied().unwrap_or(false);
        let view = names.sign(&rule::view_bytes(&fleet, &account, &repo, head.as_ref(), migrated, &nonce, now));
        Ok(Reply::json(json!({
            "head": current, "migrated": migrated, "nonce": q.nonce, "at": now,
            "signature": hex::encode(view.to_bytes()),
        })))
    }

    // POST /v1/git/visibility/migrated {account, by, time, signature}: every
    // repository the account had is ordered (its device saw every box and
    // ordered each one's newest record); from then on a new repository's
    // first record is ordered from any view
    pub fn git_visibility_migrated(&mut self, body: &[u8], now: u64) -> Reply {
        answer(self.git_visibility_migrated_inner(body, now))
    }

    fn git_visibility_migrated_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let m: Migrated = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&m.account).map_err(Failure::Malformed)?;
        let by = hex32(&m.by).map_err(Failure::Malformed)?;
        let sig = sig64(&m.signature)?;
        let bytes = rule::migrated_bytes(&self.owner(), &account, m.time);
        if let Some(r) = self.visibility_speaker(&account, &by, &bytes, &sig, m.time, now, true)? {
            return Ok(r);
        }
        if let Some(r) = self.visibility_needs(&account, None) {
            return Ok(r);
        }
        let mut r = Reply::json(json!({ "migrated": true }));
        if self.visibility.migrated.get(&account) != Some(&true) {
            self.visibility.migrated.insert(account, true);
            r.writes.put.insert(migrated_key(&account), "1".into());
        }
        Ok(r)
    }
}

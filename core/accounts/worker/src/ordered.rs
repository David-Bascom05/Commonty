// The order of members' key lists and public buckets
// (docs/design/limited-keys.md): for each, its number, digest and whether it
// says public. The rules are commonty_accounts_limited::ordered.
//
// Rows are stored under `~o:<account>:<id>` with their count under
// `~om:<account>`, read when first asked for (a cold start loads nothing of
// them). Only a device of the account orders; whoever knows an id may ask.

use crate::service::{Failure, Reply, Service, Writes};
use crate::wire::{hex32, Malformed};
use commonty_accounts_limited::ordered::{self as rule, Order};
use ed25519_dalek::Signer;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const PREFIX: &str = "~o:";
pub const COUNT: &str = "~om:";
// lists an account may have, and changes it may order an hour
pub const MOST: u32 = 200;
pub const RATE: u32 = 600;
// lists in one question
pub const MOST_ASKED: usize = 100;
// absent rows remembered, so that asking for made-up ids does not grow memory
const REMEMBERED: usize = 10_000;

type Key = [u8; 32];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OrderJson {
    pub number: u64,
    pub digest: String,
    pub public: bool,
}

impl OrderJson {
    pub fn order(&self) -> Option<Order> {
        Some(Order { number: self.number, digest: hex32(&self.digest).ok()?, public: self.public })
    }
}

#[derive(Default, Debug)]
pub struct Ordered {
    rows: BTreeMap<(Key, Key), Option<OrderJson>>,
    counts: BTreeMap<Key, u32>,
    rate: BTreeMap<Key, (u64, u32)>,
}

fn row_key(account: &Key, id: &Key) -> String {
    format!("{PREFIX}{}:{}", hex::encode(account), hex::encode(id))
}

fn count_key(account: &Key) -> String {
    format!("{COUNT}{}", hex::encode(account))
}

impl Ordered {
    // an expired account's rows, from memory (closing.rs; the caller deletes
    // them from storage)
    pub fn forget(&mut self, account: &Key) {
        self.rows.retain(|(a, _), _| a != account);
        self.counts.remove(account);
        self.rate.remove(account);
    }

    pub fn supply(&mut self, key: &str, value: Option<String>) {
        if let Some(rest) = key.strip_prefix(PREFIX) {
            let Some((a, i)) = rest.split_once(':') else { return };
            let (Ok(a), Ok(i)) = (hex32(a), hex32(i)) else { return };
            if self.rows.len() >= REMEMBERED {
                self.rows.clear();
            }
            self.rows.insert((a, i), value.and_then(|v| serde_json::from_str(&v).ok()));
        } else if let Some(a) = key.strip_prefix(COUNT) {
            if let Ok(a) = hex32(a) {
                self.counts.insert(a, value.and_then(|v| v.parse().ok()).unwrap_or(0));
            }
        }
    }
}

#[derive(Deserialize)]
struct Ordering {
    account: String,
    by: String,
    id: String,
    number: u64,
    digest: String,
    public: bool,
    time: u64,
    signature: String,
}

#[derive(Deserialize)]
struct Asking {
    account: String,
    id: String,
    nonce: String,
}

#[derive(Deserialize)]
struct AskingMany {
    lists: Vec<(String, String)>,
    nonce: String,
}

fn answer(r: Result<Reply, Failure>) -> Reply {
    r.unwrap_or_else(|f| Reply::error(f.status(), &f.message()))
}

fn need(keys: Vec<String>) -> Reply {
    let mut r = Reply::error(503, "reading");
    r.need = keys;
    r
}

impl Service {
    // POST /v1/ordered {account, by, id, number, digest, public, time,
    // signature}: the list ordered as the next; 409 with what is there when
    // the order is past it
    pub fn order_list(&mut self, body: &[u8], now: u64) -> Reply {
        answer(self.order_list_inner(body, now))
    }

    fn order_list_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let o: Ordering = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&o.account).map_err(Failure::Malformed)?;
        let by = hex32(&o.by).map_err(Failure::Malformed)?;
        let id = hex32(&o.id).map_err(Failure::Malformed)?;
        let next = Order { number: o.number, digest: hex32(&o.digest).map_err(Failure::Malformed)?, public: o.public };
        let mut sig = [0u8; 64];
        hex::decode_to_slice(&o.signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
        let bytes = rule::order_bytes(&self.owner(), &account, &id, &next, o.time);
        if let Some(r) = self.visibility_speaker(&account, &by, &bytes, &sig, o.time, now, true)? {
            return Ok(r);
        }
        let mut missing = Vec::new();
        if !self.ordered.rows.contains_key(&(account, id)) {
            missing.push(row_key(&account, &id));
        }
        if !self.ordered.counts.contains_key(&account) {
            missing.push(count_key(&account));
        }
        if !missing.is_empty() {
            return Ok(need(missing));
        }
        let current = self.ordered.rows.get(&(account, id)).cloned().flatten();
        let there = current.as_ref().and_then(OrderJson::order);
        if current.is_some() && there.is_none() {
            return Err(Failure::Corrupt(0));
        }
        // a retry answers what is there, unchanged and uncounted
        if there == Some(next) {
            return Ok(Reply::json(json!({ "head": current })));
        }
        if rule::follows(there.as_ref(), &next).is_err() {
            let mut r = Reply::error(409, "a newer list is ordered: sync and try again");
            r.body = json!({ "error": "a newer list is ordered: sync and try again", "head": current }).to_string();
            return Ok(r);
        }
        let count = self.ordered.counts.get(&account).copied().unwrap_or(0);
        if there.is_none() && count >= MOST {
            return Ok(Reply::error(429, "this account has as many key lists and public buckets as it may"));
        }
        let hour = now / 3600;
        let (h, used) = self.ordered.rate.get(&account).copied().unwrap_or((hour, 0));
        let used = if h == hour { used } else { 0 };
        if used >= RATE {
            return Ok(Reply::error(429, "too many changes this hour: try again later"));
        }
        let stored = OrderJson { number: next.number, digest: hex::encode(next.digest), public: next.public };
        let mut w = Writes::default();
        if there.is_none() {
            self.ordered.counts.insert(account, count + 1);
            w.put.insert(count_key(&account), (count + 1).to_string());
        }
        w.put.insert(row_key(&account, &id), serde_json::to_string(&stored).map_err(|_| Failure::Malformed(Malformed::Json))?);
        self.ordered.rows.insert((account, id), Some(stored.clone()));
        self.ordered.rate.insert(account, (hour, used + 1));
        let mut r = Reply::json(json!({ "head": stored }));
        r.writes = w;
        Ok(r)
    }

    // POST /v1/ordered/read {account, id, nonce}: {head, nonce, at,
    // signature}, the names key's signature over all of it (view_bytes)
    pub fn read_list(&mut self, body: &[u8], now: u64) -> Reply {
        answer(self.read_list_inner(body, now))
    }

    fn read_list_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let q: Asking = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&q.account).map_err(Failure::Malformed)?;
        let id = hex32(&q.id).map_err(Failure::Malformed)?;
        let nonce = hex32(&q.nonce).map_err(Failure::Malformed)?;
        let Some(names) = self.names_signer() else {
            return Ok(Reply::error(503, "no names key"));
        };
        if !self.ordered.rows.contains_key(&(account, id)) {
            return Ok(need(vec![row_key(&account, &id)]));
        }
        let current = self.ordered.rows.get(&(account, id)).cloned().flatten();
        let there = current.as_ref().and_then(OrderJson::order);
        let view = names.sign(&rule::view_bytes(&self.owner(), &account, &id, there.as_ref(), &nonce, now));
        Ok(Reply::json(json!({ "head": current, "nonce": q.nonce, "at": now, "signature": hex::encode(view.to_bytes()) })))
    }

    // POST /v1/ordered/read-many {lists: [[account, id], ...], nonce}:
    // {heads, nonce, at, signature}, the heads in the order asked and one
    // signature over all of it (views_bytes): one question for a box that
    // serves many members
    pub fn read_lists(&mut self, body: &[u8], now: u64) -> Reply {
        answer(self.read_lists_inner(body, now))
    }

    fn read_lists_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let q: AskingMany = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        if q.lists.len() > MOST_ASKED {
            return Ok(Reply::error(400, "too many lists in one question"));
        }
        let nonce = hex32(&q.nonce).map_err(Failure::Malformed)?;
        let mut asked = Vec::new();
        for (account, id) in &q.lists {
            asked.push((hex32(account).map_err(Failure::Malformed)?, hex32(id).map_err(Failure::Malformed)?));
        }
        let Some(names) = self.names_signer() else {
            return Ok(Reply::error(503, "no names key"));
        };
        let missing: Vec<String> =
            asked.iter().filter(|k| !self.ordered.rows.contains_key(k)).map(|(a, i)| row_key(a, i)).collect();
        if !missing.is_empty() {
            return Ok(need(missing));
        }
        let heads: Vec<Option<OrderJson>> = asked.iter().map(|k| self.ordered.rows.get(k).cloned().flatten()).collect();
        let views: Vec<rule::View> =
            asked.iter().zip(&heads).map(|((a, i), h)| (*a, *i, h.as_ref().and_then(OrderJson::order))).collect();
        let signature = names.sign(&rule::views_bytes(&self.owner(), &views, &nonce, now));
        Ok(Reply::json(json!({ "heads": heads, "nonce": q.nonce, "at": now, "signature": hex::encode(signature.to_bytes()) })))
    }
}

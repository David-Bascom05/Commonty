// Organisations and sharing (docs/design/accounts.md, Access): founding an
// organisation's name, its access record and a person's own, changes signed
// by a device, and every record fetched checked whole against the names log.
// Nothing the Worker says about who may do what is taken on its word.

use crate::users::{hex32, Speaker, Users};
use commonty_accounts_core::access::{Access, Kind};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::orgs::{change_bytes, check_chain, mine_bytes, Chain, Stored};
use commonty_accounts_worker::wire::{org_key, Act};
use serde_json::{json, Value};

// a record an account belongs to, as the Worker lists it (checked when read)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub record: Key,
    pub whose: Key,
    pub kind: String,
}

fn random_id() -> Result<Key, String> {
    let mut id = [0u8; 32];
    getrandom::getrandom(&mut id).map_err(|e| format!("no randomness: {e}"))?;
    Ok(id)
}

impl Users {
    // The account founds an organisation: its name in the names log, its key
    // made from the founding. Returns the organisation's key.
    pub fn found(&self, account: &Key, by: &dyn Speaker, name: &str) -> Result<Key, String> {
        let n = Name::new(name.as_bytes()).ok_or("that name is not allowed")?;
        let st = self.state()?;
        let seq = Users::next_names_seq(&st, account);
        let k = org_key(&self.owner(), account, seq, n.bytes());
        let act = Act::Names(Entry {
            signer: *account,
            seq,
            action: Action::Found(n, k),
            at: 0,
        });
        self.submit(vec![self.signed(&act, by)], json!({}))?;
        Ok(k)
    }

    // One change to a record, signed by one of the account's ways.
    pub fn access_change(&self, record: &Key, index: u64, account: &Key, by: &dyn Speaker, op: &Value) -> Result<(), String> {
        let op = op.to_string();
        let sig = by.sign(&change_bytes(&self.owner(), record, index, account, &by.public(), &op));
        let body = json!({
            "record": hex::encode(record), "index": index, "account": hex::encode(account),
            "by": hex::encode(by.public()), "op": op, "signature": hex::encode(sig),
        });
        self.raw("POST", "/v1/access", body.to_string().as_bytes()).map(|_| ())
    }

    // A new record: an organisation's (its founder only) or the account's own.
    pub fn access_create(&self, account: &Key, by: &dyn Speaker, whose: &Key, kind: Kind) -> Result<Key, String> {
        let id = random_id()?;
        let kind = match kind {
            Kind::Family => "family",
            Kind::Work => "work",
            Kind::Personal => "personal",
        };
        self.access_change(&id, 0, account, by, &json!({ "do": "create", "kind": kind, "whose": hex::encode(whose) }))?;
        Ok(id)
    }

    // The records the account belongs to.
    pub fn access_mine(&self, account: &Key, by: &dyn Speaker, now: u64) -> Result<Vec<Listed>, String> {
        let sig = by.sign(&mine_bytes(&self.owner(), account, &by.public(), now));
        let v = self.raw(
            "POST",
            "/v1/access/mine",
            json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "at": now,
                    "signature": hex::encode(sig) })
            .to_string()
            .as_bytes(),
        )?;
        v.as_array()
            .ok_or("the users service's records are not a list")?
            .iter()
            .map(|r| {
                Ok(Listed {
                    record: hex32(r["record"].as_str().unwrap_or_default())?,
                    whose: hex32(r["whose"].as_str().unwrap_or_default())?,
                    kind: r["kind"].as_str().unwrap_or_default().to_string(),
                })
            })
            .collect()
    }

    // A record fetched and checked whole: every change signed by a way of a
    // member, against the names log as it stood then, under the access rules.
    // A record shorter than one seen before is refused.
    pub fn access_read(&self, record: &Key) -> Result<Chain, String> {
        self.state()?;
        let v = self.raw("GET", &format!("/v1/access/{}", hex::encode(record)), b"")?;
        let changes: Vec<Stored> =
            serde_json::from_value(v["changes"].clone()).map_err(|_| "the users service's record is not a record")?;
        let names = self.records();
        let ch = check_chain(&self.owner(), Some(self.admins()), &names, record, &changes)
            .map_err(|f| format!("the access record does not check out: {}", f.message()))?;
        let mut seen = self.access_seen.lock().unwrap_or_else(|e| e.into_inner());
        let longest = seen.get(record).copied().unwrap_or(0);
        if ch.changes.len() < longest {
            return Err("the users service's access record got shorter: it is not to be trusted".into());
        }
        seen.insert(*record, ch.changes.len());
        Ok(ch)
    }

    // the record as the rules fold it, and where the next change goes
    pub fn access_state(&self, record: &Key) -> Result<(Access, u64), String> {
        let ch = self.access_read(record)?;
        let next = ch.changes.len() as u64;
        Ok((ch.access, next))
    }
}

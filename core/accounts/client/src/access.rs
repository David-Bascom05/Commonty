// Organisations and sharing (docs/design/accounts.md, Access): founding an
// organisation's name, its access record and a person's own, changes signed
// by a device, and every record fetched checked whole against the names log.
// Nothing the Worker says about who may do what is taken on its word.

use crate::users::{hex32, Speaker, Users};
use commonty_accounts_core::access::{act, Access, Kind};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::invited::{read_bytes, step_bytes, About, taken_in, taken_since, Invitation, Say};
use commonty_accounts_worker::orgs::{change_bytes, mine_bytes, op_from, page_bytes, Parsed, record_id, Chain, Checker, Seen, Stored, PAGE, RECORD_CHANGES};
use commonty_accounts_worker::wire::{org_key, Act};
use serde_json::{json, Value};

// a record an account belongs to, as the Worker lists it (checked when read)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub record: Key,
    pub whose: Key,
    pub kind: String,
    /// somebody said yes to being in it and is not in yet
    pub accepted: bool,
}

/// An invitation, as the Worker lists it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invited {
    pub record: Key,
    pub whose: Key,
    pub kind: String,
    pub person: Key,
    /// the change it is to, who invited, and the person's yes
    pub what: Invitation,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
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

    // One change to a record, signed by one of the account's ways, at the
    // end of the names log as checked just now and at this device's time
    // (never before the log's last record).
    pub fn access_change(&self, record: &Key, index: u64, account: &Key, by: &dyn Speaker, op: &Value) -> Result<(), String> {
        self.state()?;
        let names = self.records();
        let head = match names.last() {
            Some(r) => hex32(&r.hash)?,
            None => [0; 32],
        };
        // never after the Worker's time, never before the logs' last records
        let worker = self.info()?["now"].as_u64().unwrap_or(0);
        let last_change = self
            .access_read(record, account, by)
            .ok()
            .and_then(|ch| ch.changes.last().map(|s| s.change.at))
            .unwrap_or(0);
        let at = now().min(worker).max(names.last().map_or(0, |r| r.at)).max(last_change);
        let seen = Seen {
            names: names.len() as u64,
            head,
            at,
        };
        let op = op.to_string();
        let sig = by.sign(&change_bytes(&self.owner(), record, index, account, &by.public(), &op, &seen));
        let body = json!({
            "record": hex::encode(record), "index": index, "account": hex::encode(account),
            "by": hex::encode(by.public()), "op": op, "names": seen.names,
            "head": if names.is_empty() { String::new() } else { hex::encode(head) }, "at": at,
            "signature": hex::encode(sig),
        });
        self.raw("POST", "/v1/access", body.to_string().as_bytes()).map(|_| ())
    }

    // A new record: an organisation's (its founder only) or the account's own.
    pub fn access_create(&self, account: &Key, by: &dyn Speaker, whose: &Key, kind: Kind) -> Result<Key, String> {
        // an organisation's or a person's one record: its id is made from whose
        let id = record_id(&self.owner(), whose);
        let kind = match kind {
            Kind::Family => "family",
            Kind::Work => "work",
            Kind::Personal => "personal",
        };
        self.access_change(&id, 0, account, by, &json!({ "do": "create", "kind": kind, "whose": hex::encode(whose) }))?;
        Ok(id)
    }

    /// Whether this service takes nobody into an organisation without their
    /// own yes (invited.rs); one from before it says nothing, and adds at once
    pub fn invites(&self) -> Result<bool, String> {
        Ok(self.info()?["invitations"] == true)
    }

    /// `account` invites `person` to
    /// what `op` gives, the record having had `next` changes
    pub fn access_invite(&self, record: &Key, next: u64, person: &Key, op: &Value, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        self.invitation(record, person, Say::Invite, &op.to_string(), About::Record(next), account, by)
    }

    /// The account answers an invitation of its own, or withdraws one of its record's
    pub fn access_answer(&self, i: &Invited, say: Say, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        self.invitation(&i.record, &i.person, say, &i.what.op, About::Invitation(&i.what.said.signature), account, by)
    }

    #[allow(clippy::too_many_arguments)]
    fn invitation(&self, record: &Key, person: &Key, say: Say, op: &str, about: About, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        let at = now().min(self.info()?["now"].as_u64().unwrap_or(0));
        let sig = by.sign(&step_bytes(&self.owner(), record, person, say, op, about, account, &by.public(), at));
        let mut body = json!({ "record": hex::encode(record), "person": hex::encode(person), "say": say, "op": op,
            "account": hex::encode(account), "by": hex::encode(by.public()), "at": at, "signature": hex::encode(sig) });
        match about {
            About::Record(changes) => body["since"] = changes.into(),
            About::Invitation(signature) => body["to"] = signature.into(),
        }
        self.raw("POST", "/v1/access/invite", body.to_string().as_bytes()).map(|_| ())
    }

    /// The invitations a record waits on, for who may invite; without a
    /// record the account's own. Each is as its inviter signed it, else left
    /// out, and shows a yes only as the person signed it
    pub fn access_invited(&self, record: Option<&Key>, account: &Key, by: &dyn Speaker) -> Result<Vec<Invited>, String> {
        let at = now().min(self.info()?["now"].as_u64().unwrap_or(0));
        let sig = by.sign(&read_bytes(&self.owner(), record, account, &by.public(), at));
        let mut body = json!({ "account": hex::encode(account), "by": hex::encode(by.public()), "at": at, "signature": hex::encode(sig) });
        if let Some(r) = record {
            body["record"] = hex::encode(r).into();
        }
        let v = self.raw("POST", "/v1/access/invited", body.to_string().as_bytes())?;
        let st = self.state()?;
        let word = |v: &Value| hex32(v.as_str().unwrap_or_default());
        v.as_array()
            .ok_or("the users service's invitations are not a list")?
            .iter()
            .map(|r| {
                let i = Invited {
                    record: word(&r["record"])?,
                    whose: word(&r["whose"])?,
                    kind: r["kind"].as_str().unwrap_or_default().into(),
                    person: word(&r["person"])?,
                    what: serde_json::from_value(r["invitation"].clone()).map_err(|_| "the users service's invitation is not one")?,
                };
                // its own, or that record's, and the record that organisation's
                let asked = record.map_or(i.person == *account, |x| *x == i.record);
                if !asked || i.record != record_id(&self.owner(), &i.whose) {
                    return Err("the users service's invitations are not the ones asked for".into());
                }
                Ok(i)
            })
            .filter_map(|i| {
                let checked = |i: Invited| Some(Invited { what: i.what.clone().checked(&self.owner(), &st, &i.record, &i.person)?, ..i });
                i.map(checked).transpose()
            })
            .collect()
    }

    /// Whoever said yes to an invitation of this record is taken in, by
    /// `account`. Both signatures count, not the service's word: the inviter
    /// may make the change now, and nothing was taken from the person since.
    /// How many came in; none at a service from before there were invitations
    pub fn access_take_in(&self, record: &Key, account: &Key, by: &dyn Speaker) -> Result<usize, String> {
        let mut came = 0;
        let all = match self.access_invited(Some(record), account, by) {
            Err(e) if e.contains("(404)") => return Ok(0),
            other => other?,
        };
        for i in all.into_iter().filter(|i| i.what.yes.is_some()) {
            let ch = self.access_read(record, account, by)?;
            let Ok(Parsed::Op(op)) = op_from(&i.what.op) else { continue };
            let inviter = hex32(&i.what.account)?;
            let after = |who: &Key| {
                let mut a = ch.access.clone();
                act(&mut a, who, &op, now(), &[]).ok().map(|()| a)
            };
            // it takes this person in and nobody else
            let takes = |a: &Access| taken_in(&ch.access, a, &op) == [i.person];
            if i.what.since > ch.changes.len() as u64 || taken_since(&ch.changes, i.what.since, &i.person) || after(&inviter).is_none() || !after(account).as_ref().is_some_and(takes) {
                continue;
            }
            let op: Value = serde_json::from_str(&i.what.op).map_err(|e| e.to_string())?;
            self.access_change(record, ch.changes.len() as u64, account, by, &op)?;
            came += 1;
        }
        Ok(came)
    }

    // for tests elsewhere: somebody is invited to `op`, says yes and is taken in
    #[doc(hidden)]
    pub fn comes_in(&self, record: &Key, boss: (&Key, &dyn Speaker), who: (&Key, &dyn Speaker), op: &Value) -> Result<(), String> {
        let (_, next) = self.access_state(record, boss.0, boss.1)?;
        self.access_invite(record, next, who.0, op, boss.0, boss.1)?;
        let i = self.access_invited(None, who.0, who.1)?.into_iter().find(|i| i.record == *record).ok_or("no invitation")?;
        self.access_answer(&i, Say::Accept, who.0, who.1)?;
        match self.access_take_in(record, boss.0, boss.1)? {
            1 => self.access_read(record, boss.0, boss.1).map(|_| ()),
            n => Err(format!("{n} came in")),
        }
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
                    accepted: r["accepted"] == true,
                })
            })
            .collect()
    }

    // A record fetched and checked whole: every change signed by a way of a
    // member, against the names log as it stood then, under the access rules.
    // A record shorter than one seen before is refused. The record as checked
    // so far is kept, so only the changes after it are fetched and checked;
    // each new change's hash chains to the kept head, so a Worker showing
    // another history is refused there.
    // Read a page at a time, each asked for with one of the account's ways:
    // only people in the record read it.
    pub fn access_read(&self, record: &Key, account: &Key, by: &dyn Speaker) -> Result<Chain, String> {
        // Keep the anchor stable for the whole check, including cached prefixes.
        let pinned = self.names_key.lock().unwrap_or_else(|e| e.into_inner());
        let names_key = pinned.ok_or("the fleet has no pinned users names key")?;
        self.state_with(Some(names_key))?;
        // taken out while it is extended: a record that fails is checked
        // from its start next time
        let kept = self.access_checked.lock().unwrap_or_else(|e| e.into_inner()).remove(record);
        let mut ck = kept.unwrap_or_else(|| Checker::new(&self.owner(), Some(self.admins()), record).attested_by(Some(names_key)));
        let names = self.records();
        let start = ck.len();
        // the last change kept is asked for again: another history of the
        // same length shows there
        let overlap = start.min(1);
        let mut seen_count: Option<u64> = None;
        let mut fetched = 0u64;
        loop {
            let from = start + fetched - if fetched == 0 { overlap } else { 0 };
            let at = now().min(self.info()?["now"].as_u64().unwrap_or(0));
            let sig = by.sign(&page_bytes(&self.owner(), record, from, account, &by.public(), at));
            let body = json!({ "record": hex::encode(record), "from": from, "account": hex::encode(account),
                "by": hex::encode(by.public()), "at": at, "signature": hex::encode(sig),
                "knows": commonty_accounts_core::access::SERVICES });
            let v = self.raw("POST", "/v1/access/read", body.to_string().as_bytes())?;
            let page: Vec<Stored> =
                serde_json::from_value(v["changes"].clone()).map_err(|_| "the users service's record is not a record")?;
            let count = v["count"].as_u64().unwrap_or(0);
            // a service from before it said so: the first four, and no more
            let knows = v["knows"].as_u64().and_then(|n| u8::try_from(n).ok()).unwrap_or(commonty_accounts_core::access::NAMED as u8);
            self.kinds_known.lock().unwrap_or_else(|e| e.into_inner()).insert(*record, knows);
            let got = page.len() as u64;
            if got > PAGE || count > RECORD_CHANGES * 2 || seen_count.is_some_and(|c| c != count) || count < start {
                return Err("the users service's record is not a record".into());
            }
            seen_count = Some(count);
            let mut page = page.as_slice();
            if fetched == 0 && overlap == 1 {
                let Some((first, rest)) = page.split_first() else {
                    return Err("the users service's access record is not the one seen before: it is not to be trusted".into());
                };
                if ck.changes.last() != Some(first) {
                    return Err("the users service's access record is not the one seen before: it is not to be trusted".into());
                }
                page = rest;
            }
            let t = now();
            for s in page {
                ck.feed(&names, s, t).map_err(|f| format!("the access record does not check out: {}", f.message()))?;
            }
            let got = page.len() as u64;
            fetched += got;
            if got == 0 || start + fetched >= count {
                break;
            }
        }
        let ch = ck.chain().map_err(|f| format!("the access record does not check out: {}", f.message()))?;
        // what was seen before must still be its start: never shorter, never another
        let mut seen = self.access_seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((len, head)) = seen.get(record) {
            let same = ch.changes.len() >= *len as usize
                && (*len == 0 || ch.changes.get(*len as usize - 1).map(|s| s.hash.as_str()) == Some(head.as_str()));
            if !same {
                return Err("the users service's access record is not the one seen before: it is not to be trusted".into());
            }
        }
        let head = ch.changes.last().map(|s| s.hash.clone()).unwrap_or_default();
        seen.insert(*record, (ch.changes.len() as u64, head));
        self.access_checked.lock().unwrap_or_else(|e| e.into_inner()).insert(*record, ck);
        Ok(ch)
    }

    /// Whether a thing of this kind reaches everybody in the record: the users
    /// service takes it and every app its people use knows it, as the service
    /// said when the record was last read. The boxes say it for themselves
    /// (`PieceStore::takes_later_kinds`)
    pub fn everybody_knows(&self, record: &Key, kind: commonty_accounts_core::access::Service) -> bool {
        let knows = self.kinds_known.lock().unwrap_or_else(|e| e.into_inner()).get(record).copied().unwrap_or(0);
        commonty_accounts_core::access::svc_index(kind) < knows
    }

    // every record checked so far, with its changes, as read (no request):
    // what a device offers its box for the private networks
    pub fn access_held(&self) -> Vec<(Key, Vec<commonty_accounts_worker::orgs::Stored>)> {
        let held = self.access_checked.lock().unwrap_or_else(|e| e.into_inner());
        held.iter().map(|(k, c)| (*k, c.changes.clone())).collect()
    }

    // every record's newest (length, head) seen, for the device to keep
    pub fn access_seen(&self) -> Vec<(Key, u64, String)> {
        let seen = self.access_seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.iter().map(|(k, (n, h))| (*k, *n, h.clone())).collect()
    }

    // what the device kept, after a restart: only ever moved forwards
    pub fn remember_access(&self, kept: &[(Key, u64, String)]) {
        let mut seen = self.access_seen.lock().unwrap_or_else(|e| e.into_inner());
        for (k, n, h) in kept {
            let newer = seen.get(k).is_none_or(|(m, _)| n > m);
            if newer {
                seen.insert(*k, (*n, h.clone()));
            }
        }
    }

    // the record as the rules fold it, and where the next change goes
    pub fn access_state(&self, record: &Key, account: &Key, by: &dyn Speaker) -> Result<(Access, u64), String> {
        let ch = self.access_read(record, account, by)?;
        let next = ch.changes.len() as u64;
        Ok((ch.access, next))
    }
}

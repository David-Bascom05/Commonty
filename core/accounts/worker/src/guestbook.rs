// The guests ledger (docs/design/games.md, Guests; compute.md, Networking):
// the Worker orders guests' steps (commonty-accounts-guests' rules: a
// member's invite link to a game server they manage, a guest taking it, a
// revoke, a leave) and signs the ledger whole with the names key after each
// change, a version that only goes up. Guests' names and grants never go out
// unasked: only a member's device reads it, with a signed request
// (`POST /v1/guests/read`); the device that took a step, and members'
// devices every READ_EVERY seconds, offer it to their box on the live change
// feed, which passes it on; every box and device checks the names
// key's signature and keeps only a newer version (commonty-network's
// `kept::Keeper`), and still lets a grant count only where the inviter may
// invite to that server by the records it holds itself.
//
// Kept under `~guests` (version, guests, the signed record) and rows of
// their own for each open invite (`~guests/i/<token>`) and each grant
// (`~guests/g/<guest>/<thing>`), read with one listing when first asked
// for; invites and grants have no cap (games.md, Guests). A step is
// signed by a device of the account taking it, over fixed bytes
// (`step_bytes`), never the JSON.

use crate::service::{Failure, Reply, Service, State};
use crate::wire::{hex32, Malformed};
use commonty_accounts_core::access::{self, Rung, Where};
use commonty_accounts_core::log;
use commonty_accounts_core::signin::{self, DEVICE};
use commonty_accounts_guests::{self as rules, Action, Grant, Guest, Guests, Invite, Step};
use ed25519_dalek::Signer;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const KEY: &str = "~guests";
/// the rows, listed with their values in one read
pub const ROWS: &str = "~guests/";
/// each open invite's row: this and its token in hex
pub const INVITES: &str = "~guests/i/";
/// each grant's row: this, the guest in hex, `/`, the thing
pub const GRANTS: &str = "~guests/g/";
/// bytes kept under KEY past which an accept, the one step that grows it,
/// waits: the object's values hold 2 MB. Every other step fits
pub const MOST_KEPT_BYTES: usize = 3 << 19;
/// what the names key signs: commonty-network's `kept` guests ledger
pub const LEDGER_DOMAIN: &[u8] = b"commonty network guests v1\0";
pub const STEP_DOMAIN: &[u8] = b"commonty guests step v1\0";
pub const READ_DOMAIN: &[u8] = b"commonty guests read v1\0";
/// how often a member's device reads the ledger to offer it (the budget's row)
pub const READ_EVERY: u64 = 21600;
// how far a step's time may be from the Worker's
pub const SKEW: u64 = 300;
// steps one account may take an hour
pub const RATE: u32 = 120;

type Key = [u8; 32];
// the ledger as held: its version, the guests, the signed record
type Held = (u64, Guests, String);

// the ledger as the names key signs it (commonty-network's `kept::Ledger`)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub version: u64,
    pub guests: Vec<LedgerGuest>,
    pub grants: Vec<LedgerGrant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerGuest {
    pub key: String,
    pub name: String,
    pub joined: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerGrant {
    pub guest: String,
    pub thing: String,
    pub by: String,
    pub at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredInvite {
    token: String,
    thing: String,
    by: String,
    expires: u64,
}

// what is kept under KEY
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Stored {
    version: u64,
    now: u64,
    guests: Vec<LedgerGuest>,
    // grants and open invites as kept before rows: read, never written
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    grants: Vec<LedgerGrant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    invites: Vec<StoredInvite>,
    // the signed ledger as it travels: {"k":"guests","body":..,"sig":..}
    record: String,
}

#[derive(Default, Debug)]
pub struct Book {
    // None: not read yet; Some(None): nothing stored
    held: Option<Option<Held>>,
    rate: BTreeMap<Key, (u64, u32)>,
    // while reading: KEY's value, and the rows with their values
    base: Option<Option<Held>>,
    rows: Option<Vec<(String, String)>>,
    // grants or invites read from KEY as kept before rows: all written to
    // rows at the next settle, and KEY then without them
    legacy: bool,
}

fn invite_of(v: &str) -> Option<Invite> {
    let x: StoredInvite = serde_json::from_str(v).ok()?;
    Some(Invite { token: hex32(&x.token).ok()?, thing: x.thing, by: hex32(&x.by).ok()?, expires: x.expires })
}

fn grant_of(v: &str) -> Option<Grant> {
    let x: LedgerGrant = serde_json::from_str(v).ok()?;
    Some(Grant { guest: hex32(&x.guest).ok()?, thing: x.thing, by: hex32(&x.by).ok()?, at: x.at })
}

fn stored_invite(i: &Invite) -> StoredInvite {
    StoredInvite { token: hex::encode(i.token), thing: i.thing.clone(), by: hex::encode(i.by), expires: i.expires }
}

fn stored_grant(x: &Grant) -> LedgerGrant {
    LedgerGrant { guest: hex::encode(x.guest), thing: x.thing.clone(), by: hex::encode(x.by), at: x.at }
}

fn invite_row(i: &Invite) -> String {
    format!("{INVITES}{}", hex::encode(i.token))
}

fn grant_row(x: &Grant) -> String {
    format!("{GRANTS}{}/{}", hex::encode(x.guest), x.thing)
}

impl Book {
    pub fn supply(&mut self, key: &str, value: Option<String>) {
        if key != KEY {
            return;
        }
        let parsed = value.and_then(|v| serde_json::from_str::<Stored>(&v).ok()).and_then(|s| {
            let g = Guests {
                guests: s.guests.iter().map(|x| Some(Guest { key: hex32(&x.key).ok()?, name: x.name.clone(), joined: x.joined })).collect::<Option<_>>()?,
                grants: s
                    .grants
                    .iter()
                    .map(|x| Some(Grant { guest: hex32(&x.guest).ok()?, thing: x.thing.clone(), by: hex32(&x.by).ok()?, at: x.at }))
                    .collect::<Option<_>>()?,
                invites: s
                    .invites
                    .iter()
                    .map(|x| Some(Invite { token: hex32(&x.token).ok()?, thing: x.thing.clone(), by: hex32(&x.by).ok()?, expires: x.expires }))
                    .collect::<Option<_>>()?,
                now: s.now,
            };
            Some((s.version, g, s.record))
        });
        self.base = Some(parsed);
    }

    /// the rows under ROWS, keys and values, from one listing
    pub fn supply_rows(&mut self, rows: Vec<(String, String)>) {
        self.rows = Some(rows);
    }

    // the ledger once KEY and the rows are read; else what to read: keys,
    // and whether to list the rows
    fn ready(&mut self) -> Result<Option<Held>, (Vec<String>, bool)> {
        if let Some(h) = &self.held {
            return Ok(h.clone());
        }
        if self.base.is_none() || self.rows.is_none() {
            let need = if self.base.is_none() { vec![KEY.to_string()] } else { vec![] };
            return Err((need, self.rows.is_none()));
        }
        let mut held = self.base.take().flatten();
        self.legacy = held.as_ref().is_some_and(|h| !h.1.invites.is_empty() || !h.1.grants.is_empty());
        let rows = self.rows.take().unwrap_or_default();
        if !rows.is_empty() {
            let h = held.get_or_insert_with(|| (0, Guests::default(), String::new()));
            for (k, v) in &rows {
                if k.starts_with(INVITES) {
                    if let Some(i) = invite_of(v).filter(|i| !h.1.invites.iter().any(|x| x.token == i.token)) {
                        h.1.invites.push(i);
                    }
                } else if k.starts_with(GRANTS) {
                    if let Some(x) = grant_of(v).filter(|x| !h.1.grants.iter().any(|y| y.guest == x.guest && y.thing == x.thing)) {
                        h.1.grants.push(x);
                    }
                }
            }
        }
        self.held = Some(held.clone());
        Ok(held)
    }
}

// about what KEY holds for `g`: its guests, and the signed record of them
// and their grants (a JSON string in JSON, escaped)
fn json<T: Serialize>(v: &T) -> Result<String, Failure> {
    serde_json::to_string(v).map_err(|_| Failure::Malformed(Malformed::Json))
}

fn kept_bytes(g: &Guests) -> usize {
    serde_json::to_string(&ledger(0, g)).map_or(usize::MAX / 4, |s| s.len()) * 5 / 2
}

// only an accept grows what KEY keeps, and only an accept waits for room:
// invites live in rows, and revoke, cancel and leave only take away
fn waits_for_room(a: &Action, g: &Guests) -> bool {
    matches!(a, Action::Accept { .. }) && kept_bytes(g) >= MOST_KEPT_BYTES
}

/// One step as a device sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Act {
    Invite { thing: String, token: String },
    Accept { token: String, name: String, proof: String },
    Revoke { guest: String, thing: String },
    CancelInvite { token: String },
    Leave { thing: Option<String> },
}

#[derive(Deserialize)]
struct Posted {
    account: String,
    by: String,
    act: Act,
    time: u64,
    signature: String,
}

/// What the device signs: the fleet, the account, the device, the time and
/// the step, one field a line.
pub fn step_bytes(fleet: &Key, account: &Key, by: &Key, act: &Act, time: u64) -> Vec<u8> {
    let mut m = STEP_DOMAIN.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(by);
    m.extend_from_slice(&time.to_be_bytes());
    let text = match act {
        Act::Invite { thing, token } => format!("invite\n{thing}\n{token}"),
        Act::Accept { token, name, proof } => format!("accept\n{token}\n{name}\n{proof}"),
        Act::Revoke { guest, thing } => format!("revoke\n{guest}\n{thing}"),
        Act::CancelInvite { token } => format!("cancel-invite\n{token}"),
        Act::Leave { thing } => format!("leave\n{}", thing.as_deref().unwrap_or("*")),
    };
    m.extend_from_slice(text.as_bytes());
    m
}

#[derive(Deserialize)]
struct ReadAsk {
    account: String,
    by: String,
    time: u64,
    signature: String,
}

/// What a member's device signs to read the ledger.
pub fn read_bytes(fleet: &Key, account: &Key, by: &Key, time: u64) -> Vec<u8> {
    let mut m = READ_DOMAIN.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(by);
    m.extend_from_slice(&time.to_be_bytes());
    m
}

fn sig64(s: &str) -> Result<[u8; 64], Failure> {
    let mut sig = [0u8; 64];
    hex::decode_to_slice(s, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
    Ok(sig)
}

fn action(a: &Act) -> Result<Action, Failure> {
    let bad = |_| Failure::Malformed(Malformed::Key);
    Ok(match a {
        Act::Invite { thing, token } => Action::Invite { thing: thing.clone(), token: hex32(token).map_err(bad)? },
        Act::Accept { token, name, proof } => Action::Accept { token: hex32(token).map_err(bad)?, name: name.clone(), proof: sig64(proof)? },
        Act::Revoke { guest, thing } => Action::Revoke { guest: hex32(guest).map_err(bad)?, thing: thing.clone() },
        Act::CancelInvite { token } => Action::CancelInvite { token: hex32(token).map_err(bad)? },
        Act::Leave { thing } => Action::Leave { thing: thing.clone() },
    })
}

// the names log's word, and the organisations' access records loaded for
// the servers they own
struct Facts<'a> {
    st: &'a State,
    orgs: BTreeMap<Key, access::Access>,
}

impl rules::Facts for Facts<'_> {
    fn is_member(&self, k: &Key) -> bool {
        let n = &self.st.names;
        !log::is_removed(n, k) && log::account_of(&n.accounts, k).is_some_and(|i| log::is_person(&n.accounts[i]))
    }
    fn is_guest(&self, k: &Key) -> bool {
        let n = &self.st.names;
        !log::is_removed(n, k) && log::account_of(&n.accounts, k).is_some_and(|i| log::is_guest_account(&n.accounts[i]))
    }
    // a game server's owner (its thing names it), or one its owning
    // organisation lets manage everything
    fn manages(&self, k: &Key, thing: &str) -> bool {
        let Some(owner) = rules::thing_owner(thing) else { return false };
        &owner == k || self.orgs.get(&owner).is_some_and(|a| access::allows(a, k, &Where::Everything, Rung::Manage))
    }
}

fn ledger(version: u64, g: &Guests) -> Ledger {
    Ledger {
        version,
        guests: g.guests.iter().map(|x| LedgerGuest { key: hex::encode(x.key), name: x.name.clone(), joined: x.joined }).collect(),
        grants: g.grants.iter().map(|x| LedgerGrant { guest: hex::encode(x.guest), thing: x.thing.clone(), by: hex::encode(x.by), at: x.at }).collect(),
    }
}

fn answer(r: Result<Reply, Failure>) -> Reply {
    r.unwrap_or_else(|f| Reply::error(f.status(), &f.message()))
}

impl Service {
    fn guest_names_signer(&self) -> Option<ed25519_dalek::SigningKey> {
        self.mail.as_ref().map(|m| m.names.clone()).or_else(|| self.access.attester.clone())
    }

    // the organisations owning the things named, loaded (Err: what to read first)
    fn guest_orgs<'a>(&mut self, things: impl Iterator<Item = &'a str>) -> Result<BTreeMap<Key, access::Access>, Vec<String>> {
        let mut out = BTreeMap::new();
        let mut need = vec![];
        for owner in things.filter_map(rules::thing_owner) {
            if out.contains_key(&owner) {
                continue;
            }
            let Some(id) = self.access.whose.get(&owner).copied() else { continue };
            match self.access.ensure(&id) {
                Ok(()) => {
                    if let Some(h) = self.access.chains.get(&id).filter(|h| !h.quarantined && !h.access.closed) {
                        out.insert(owner, h.access.clone());
                    }
                }
                Err(k) => need.push(k),
            }
        }
        if need.is_empty() {
            Ok(out)
        } else {
            Err(need)
        }
    }

    // the ledger held, or what to read first
    fn guests_held(&mut self) -> Result<Option<Held>, Box<Reply>> {
        match self.guestbook.ready() {
            Ok(h) => Ok(h),
            Err((need, list)) => {
                let mut r = Reply::error(503, "reading");
                r.need = need;
                r.list = list.then(|| ROWS.to_string());
                Err(Box::new(r))
            }
        }
    }

    // tidies the ledger by the facts now, and when what it says changed (or
    // it was never signed), signs the next version; the writes to keep it
    fn guests_settle(&mut self, version: u64, mut g: Guests, record: String, orgs: BTreeMap<Key, access::Access>, now: u64, force: bool) -> Result<Reply, Failure> {
        let before = ledger(version, &g);
        let st = self.state().clone();
        rules::tidy(&mut g, &Facts { st: &st, orgs }, now);
        let legacy = std::mem::take(&mut self.guestbook.legacy);
        let changed = force || ledger(version, &g) != before || record.is_empty() || legacy;
        let (version, record) = if changed {
            let Some(names) = self.guest_names_signer() else {
                self.guestbook.legacy = legacy;
                return Ok(Reply::error(503, "no names key"));
            };
            let next = version + 1;
            let body = serde_json::to_string(&ledger(next, &g)).map_err(|_| Failure::Malformed(Malformed::Json))?;
            let mut m = LEDGER_DOMAIN.to_vec();
            m.extend_from_slice(body.as_bytes());
            let sig = hex::encode(names.sign(&m).to_bytes());
            (next, json!({ "k": "guests", "body": body, "sig": sig }).to_string())
        } else {
            (version, record)
        };
        let mut r = Reply::json(serde_json::from_str(&record).unwrap_or_default());
        // each open invite and each grant in its own row: put the new (all
        // of them once, for what KEY kept before rows), delete the gone
        let was = self.guestbook.held.clone().flatten().map(|h| h.1).unwrap_or_default();
        for i in g.invites.iter().filter(|i| legacy || !was.invites.contains(i)) {
            r.writes.put.insert(invite_row(i), json(&stored_invite(i))?);
        }
        for x in g.grants.iter().filter(|x| legacy || !was.grants.contains(x)) {
            r.writes.put.insert(grant_row(x), json(&stored_grant(x))?);
        }
        let gone_invites = was.invites.iter().filter(|i| !g.invites.iter().any(|x| x.token == i.token)).map(invite_row);
        let gone_grants = was.grants.iter().filter(|x| !g.grants.iter().any(|y| y.guest == x.guest && y.thing == x.thing)).map(grant_row);
        r.writes.delete.extend(gone_invites.chain(gone_grants));
        let moved = changed || was.invites != g.invites || was.grants != g.grants;
        if changed {
            let l = ledger(version, &g);
            let stored = Stored {
                version,
                now: g.now,
                guests: l.guests,
                grants: vec![],
                invites: vec![],
                record: record.clone(),
            };
            r.writes.put.insert(KEY.into(), serde_json::to_string(&stored).map_err(|_| Failure::Malformed(Malformed::Json))?);
        }
        if moved {
            self.guestbook.held = Some(Some((version, g, record)));
        }
        Ok(r)
    }

    // a device of the account, by its signature over `bytes` at a time near
    // the Worker's (Some(reply): refused in words)
    fn guest_speaker(&self, account: &Key, by: &Key, bytes: &[u8], sig: &[u8; 64], time: u64, now: u64) -> Result<Option<Reply>, Failure> {
        if time.abs_diff(now) > SKEW {
            return Ok(Some(Reply::error(400, "the device's clock is more than five minutes from the Worker's")));
        }
        if !crate::wire::ed_ok(by, bytes, sig) {
            return Err(Failure::BadSignature);
        }
        let st = self.state();
        let Some(i) = signin::find(&st.signin, account) else {
            return Err(Failure::SignIn(signin::SignInRefused::NotRegistered));
        };
        if !st.signin.accounts[i].ways.iter().any(|w| w.key == *by && w.kind == DEVICE) {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        self.permits(st, account, by, signin::Power::Use)?;
        Ok(None)
    }

    // whether a read of the ledger is a member's device's (Some: refused)
    fn guests_reader(&self, body: &[u8], now: u64) -> Result<Option<Reply>, Failure> {
        let q: ReadAsk = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&q.account).map_err(Failure::Malformed)?;
        let by = hex32(&q.by).map_err(Failure::Malformed)?;
        let sig = sig64(&q.signature)?;
        if let Some(r) = self.guest_speaker(&account, &by, &read_bytes(&self.owner(), &account, &by, q.time), &sig, q.time, now)? {
            return Ok(Some(r));
        }
        let n = &self.state().names;
        let member = !log::is_removed(n, &account) && log::account_of(&n.accounts, &account).is_some_and(|i| log::is_person(&n.accounts[i]));
        Ok((!member).then(|| Reply::error(403, "only members' devices read the guests ledger")))
    }

    // POST /v1/guests/read {account, by, time, signature}: the signed
    // ledger, {"k":"guests","body","sig"}, as the feed carries it, for a
    // member's device only; tidied first (a member who left takes their grants)
    pub fn guests_read(&mut self, body: &[u8], now: u64) -> Reply {
        match self.guests_reader(body, now) {
            Ok(Some(r)) => return r,
            Err(f) => return Reply::error(f.status(), &f.message()),
            Ok(None) => {}
        }
        let (version, g, record) = match self.guests_held() {
            Ok(h) => h.unwrap_or((0, Guests::default(), String::new())),
            Err(r) => return *r,
        };
        let things: Vec<String> = g.grants.iter().map(|x| x.thing.clone()).chain(g.invites.iter().map(|x| x.thing.clone())).collect();
        let orgs = match self.guest_orgs(things.iter().map(String::as_str)) {
            Ok(o) => o,
            Err(need) => {
                let mut r = Reply::error(503, "reading");
                r.need = need;
                return r;
            }
        };
        answer(self.guests_settle(version, g, record, orgs, now, false))
    }

    // POST /v1/guests {account, by, act, time, signature}: one step taken,
    // answered with the newly signed ledger
    pub fn guests_step(&mut self, body: &[u8], now: u64) -> Reply {
        answer(self.guests_step_inner(body, now))
    }

    fn guests_step_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let p: Posted = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let account = hex32(&p.account).map_err(Failure::Malformed)?;
        let by = hex32(&p.by).map_err(Failure::Malformed)?;
        let sig = sig64(&p.signature)?;
        if let Some(r) = self.guest_speaker(&account, &by, &step_bytes(&self.owner(), &account, &by, &p.act, p.time), &sig, p.time, now)? {
            return Ok(r);
        }
        let st = self.state().clone();
        let (version, mut g, record) = match self.guests_held() {
            Ok(h) => h.unwrap_or((0, Guests::default(), String::new())),
            Err(r) => return Ok(*r),
        };
        let act = action(&p.act)?;
        let mut things: Vec<String> = g.grants.iter().map(|x| x.thing.clone()).chain(g.invites.iter().map(|x| x.thing.clone())).collect();
        match &act {
            Action::Invite { thing, .. } | Action::Revoke { thing, .. } => things.push(thing.clone()),
            _ => {}
        }
        let orgs = match self.guest_orgs(things.iter().map(String::as_str)) {
            Ok(o) => o,
            Err(need) => {
                let mut r = Reply::error(503, "reading");
                r.need = need;
                return Ok(r);
            }
        };
        let hour = now / 3600;
        let (h, used) = self.guestbook.rate.get(&account).copied().unwrap_or((hour, 0));
        let used = if h == hour { used } else { 0 };
        if used >= RATE {
            return Ok(Reply::error(429, "too many guest steps this hour: try again later"));
        }
        // the Worker's time, never going back
        let step = Step { signer: account, action: act, at: now.max(g.now) };
        if waits_for_room(&step.action, &g) {
            return Ok(Reply::error(503, "the guests ledger needs pages before it takes more guests"));
        }
        rules::apply(&mut g, &Facts { st: &st, orgs: orgs.clone() }, &step).map_err(|e| Failure::Access(format!("{e:?}")))?;
        self.guestbook.rate.insert(account, (hour, used + 1));
        self.guests_settle(version, g, record, orgs, now, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bytes_a_step_signs_name_every_field() {
        let a = Act::Revoke { guest: "aa".into(), thing: "game:x".into() };
        let b = Act::Revoke { guest: "aa".into(), thing: "game:y".into() };
        assert_ne!(step_bytes(&[1; 32], &[2; 32], &[3; 32], &a, 5), step_bytes(&[1; 32], &[2; 32], &[3; 32], &b, 5));
        assert_ne!(step_bytes(&[1; 32], &[2; 32], &[3; 32], &a, 5), step_bytes(&[1; 32], &[2; 32], &[3; 32], &a, 6));
        assert_ne!(step_bytes(&[1; 32], &[2; 32], &[3; 32], &a, 5), step_bytes(&[9; 32], &[2; 32], &[3; 32], &a, 5));
        let j: Act = serde_json::from_str(r#"{"do":"leave","thing":null}"#).unwrap();
        assert_eq!(j, Act::Leave { thing: None });
    }

    // invites and grants, with no cap, each in a row of their own, read
    // back from one listing; what KEY kept before rows is taken in too
    #[test]
    fn invites_and_grants_live_in_rows_read_from_one_listing() {
        let mut b = Book::default();
        assert_eq!(b.ready().unwrap_err(), (vec![KEY.to_string()], true));
        let old = Stored {
            version: 3,
            now: 5,
            guests: vec![],
            grants: vec![],
            invites: vec![StoredInvite { token: "11".repeat(32), thing: "game:x".into(), by: "01".repeat(32), expires: 9 }],
            record: String::new(),
        };
        b.supply(KEY, Some(serde_json::to_string(&old).unwrap()));
        assert_eq!(b.ready().unwrap_err(), (vec![], true));
        let i = Invite { token: [0x22; 32], thing: "game:x".into(), by: [1; 32], expires: 9 };
        // (two guests on one thing among them)
        let grants: Vec<Grant> = (0..499u32)
            .map(|n| Grant { guest: [(n % 250) as u8; 32], thing: format!("game:x{n}"), by: [1; 32], at: 1 })
            .chain([Grant { guest: [251; 32], thing: "game:x0".into(), by: [1; 32], at: 1 }])
            .collect();
        let mut rows = vec![(invite_row(&i), json(&stored_invite(&i)).unwrap())];
        rows.extend(grants.iter().map(|x| (grant_row(x), json(&stored_grant(x)).unwrap())));
        b.supply_rows(rows);
        let (v, g, _) = b.ready().unwrap().unwrap();
        assert_eq!((v, g.invites.len(), g.grants.len()), (3, 2, 500));
        assert!(b.legacy, "the invite KEY kept goes to a row at the next settle");
        // what is written under KEY carries no invites and no grants
        let st = Stored { invites: vec![], grants: vec![], ..old };
        let kept = serde_json::to_string(&st).unwrap();
        assert!(!kept.contains("invites") && !kept.contains("grants"));
    }

    // invites and grants the ledger lets go (run out, or their inviter
    // gone) leave their rows: nothing of them is kept
    #[test]
    fn invites_and_grants_that_go_leave_their_rows() {
        let mut s = Service::new([7; 32], vec![]);
        s.set_mail(Some(crate::mailside::MailSide {
            names: ed25519_dalek::SigningKey::from_bytes(&[91; 32]),
            users: ed25519_dalek::SigningKey::from_bytes(&[92; 32]),
            link_origin: String::new(),
        }));
        let i = Invite { token: [0x22; 32], thing: "game:x".into(), by: [1; 32], expires: 50 };
        let x = Grant { guest: [2; 32], thing: "game:x".into(), by: [1; 32], at: 1 };
        let g = Guests { guests: vec![Guest { key: [2; 32], name: "gus".into(), joined: 1 }], grants: vec![x.clone()], invites: vec![i.clone()], now: 1 };
        s.guestbook.held = Some(Some((1, g.clone(), String::new())));
        let r = s.guests_settle(1, g, String::new(), BTreeMap::new(), 100, false).unwrap();
        assert!(r.writes.delete.contains(&invite_row(&i)) && r.writes.delete.contains(&grant_row(&x)), "{:?}", r.writes.delete);
        let (_, held, _) = s.guestbook.held.clone().flatten().unwrap();
        assert!(held.invites.is_empty() && held.grants.is_empty());
    }

    // a ledger past its room: an accept waits, nothing else does
    #[test]
    fn only_an_accept_waits_for_room() {
        let mut g = Guests::default();
        for n in 0..4000u32 {
            let mut k = [3; 32];
            k[..4].copy_from_slice(&n.to_le_bytes());
            g.guests.push(Guest { key: k, name: format!("guest number {n}"), joined: 1 });
            g.grants.push(Grant { guest: k, thing: format!("game:{n:064x}:server"), by: [1; 32], at: 1 });
        }
        assert!(kept_bytes(&g) >= MOST_KEPT_BYTES);
        // about two and a half times the text, not more
        assert!(kept_bytes(&g) < serde_json::to_string(&ledger(0, &g)).unwrap().len() * 3);
        assert!(waits_for_room(&Action::Accept { token: [9; 32], name: "x".into(), proof: [0; 64] }, &g));
        for a in [
            Action::Invite { thing: "game:x".into(), token: [9; 32] },
            Action::Revoke { guest: [3; 32], thing: "game:x".into() },
            Action::CancelInvite { token: [9; 32] },
            Action::Leave { thing: None },
        ] {
            assert!(!waits_for_room(&a, &g), "{a:?}");
        }
        assert!(!waits_for_room(&Action::Accept { token: [9; 32], name: "x".into(), proof: [0; 64] }, &Guests::default()));
    }

    // with many grants, the steps that take away still apply, and none of
    // them is held back by size
    #[test]
    fn many_grants_and_revoke_cancel_leave_still_apply() {
        struct F;
        impl rules::Facts for F {
            fn is_member(&self, k: &Key) -> bool { k[0] == 1 }
            fn is_guest(&self, k: &Key) -> bool { k[0] != 1 }
            fn manages(&self, k: &Key, _t: &str) -> bool { k[0] == 1 }
        }
        let mut g = Guests::default();
        for n in 0..5000u32 {
            g.grants.push(Grant { guest: [2, (n >> 8) as u8, n as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], thing: format!("game:x{n}"), by: [1; 32], at: 1 });
        }
        g.invites.push(Invite { token: [9; 32], thing: "game:x0".into(), by: [1; 32], expires: 100 });
        let leaver = g.grants[1].guest;
        for k in [g.grants[0].guest, leaver] {
            g.guests.push(Guest { key: k, name: "gus".into(), joined: 1 });
        }
        for (signer, a) in [
            ([1; 32], Action::Revoke { guest: g.grants[0].guest, thing: "game:x0".into() }),
            ([1; 32], Action::CancelInvite { token: [9; 32] }),
            (leaver, Action::Leave { thing: None }),
        ] {
            rules::apply(&mut g, &F, &Step { signer, action: a, at: 10 }).unwrap();
        }
        assert_eq!(g.grants.len(), 4998);
        assert!(g.invites.is_empty());
    }
}

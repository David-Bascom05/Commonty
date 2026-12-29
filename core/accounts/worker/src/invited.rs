// Invitations into organisations (docs/design/accounts.md, Organisations): an
// organisation's record takes nobody in without their own yes. Whoever may
// make the change that takes a person in signs it as an invitation; the
// person signs yes to that very change, or no; only then does the record take
// it, from whoever may make it. The record itself says nothing of this, so
// every device and box reads it as before.
//
// An invitation is one stored value under its person, with a mark under its
// record; both go with the answer no, with the invitation withdrawn, with the
// change made, and with anything the person had in the record being taken from
// them. It runs out after `LASTS`. What the inviter and the person signed is
// kept and handed out with it, so the device that makes the change takes
// neither on the Worker's word. Each counts while the way that signed it
// speaks for them: with the inviter's gone there is no invitation, with the
// person's gone they are asked again.

use crate::orgs::{op_from, record_id, takes_back, where_json, who_json, Book, Parsed, Stored, AT_SLACK, OP_MAX};
use crate::service::{Failure, Reply, State, Writes};
use crate::wire::{hex32, Malformed};
use commonty_accounts_core::access::{act, allows, belongs, level, role_of, same_where, same_who, Access, Grant, Kind, Op, Rung, Where, Who};
use commonty_accounts_core::log::{self, Key};
use commonty_accounts_core::signin;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const STEP_DOMAIN: &[u8] = b"commonty access invitation v1\n";
pub const READ_DOMAIN: &[u8] = b"commonty access invitations v1\n";
/// `~i:<person>:<record>`: an invitation
pub const STORED: &str = "~i:";
/// `~j:<record>:<person>`: that there is one
pub const MARK: &str = "~j:";
/// `~k:<record>`: somebody said yes and is not in yet; said with the records
/// an account belongs to, so no device asks for it
pub const YES: &str = "~k:";
/// How long one is good for, and the yes to it
pub const LASTS: u64 = 30 * 24 * 60 * 60;
/// Invitations of one record that wait at once
pub const WAITING: usize = 200;
/// Invitations of one person that one answer lists
pub const LISTED: usize = 100;

/// What is said about an invitation
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Say {
    /// by who may make the change: the person is invited
    Invite,
    /// by the same: they no longer are
    Withdraw,
    /// by the person: yes
    Accept,
    /// by the person: no
    Decline,
}

/// What is said is about
#[derive(Clone, Copy, Debug)]
pub enum About<'a> {
    /// a new invitation, to the record as it is with this many changes: it is
    /// good for nobody something was taken from since
    Record(u64),
    /// the invitation with this signature of its inviter's. An answer is to
    /// that one and to none made before or after it, whatever is said of them
    Invitation(&'a str),
}

/// The bytes a way signs for `say`. `op` is the change as its text
#[allow(clippy::too_many_arguments)]
pub fn step_bytes(owner: &Key, record: &Key, person: &Key, say: Say, op: &str, about: About, account: &Key, by: &Key, at: u64) -> Vec<u8> {
    let mut b = STEP_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(record);
    b.extend_from_slice(person);
    b.push(match say {
        Say::Invite => 0,
        Say::Withdraw => 1,
        Say::Accept => 2,
        Say::Decline => 3,
    });
    b.extend_from_slice(&Sha256::digest(op.as_bytes()));
    match about {
        About::Record(changes) => b.extend_from_slice(&changes.to_be_bytes()),
        About::Invitation(signature) => b.extend_from_slice(&Sha256::digest(signature.as_bytes())),
    }
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b
}

/// The bytes a way signs to read invitations: a record's, or with none the
/// account's own
pub fn read_bytes(owner: &Key, record: Option<&Key>, account: &Key, by: &Key, at: u64) -> Vec<u8> {
    let mut b = READ_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.push(record.is_some() as u8);
    b.extend_from_slice(record.unwrap_or(&[0; 32]));
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&at.to_be_bytes());
    b
}

/// What one side signed: the way, when, and the signature
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub by: String,
    pub at: u64,
    pub signature: String,
}

/// An invitation as kept
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    /// the change it is to, as its text (`op_from`)
    pub op: String,
    /// who invited
    pub account: String,
    pub said: Said,
    /// how many changes the record had then
    pub since: u64,
    /// the Worker's time then: it runs out from it
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yes: Option<Said>,
}

impl Invitation {
    fn over(&self, now: u64) -> bool {
        now > self.at.saturating_add(LASTS)
    }

    // as it counts now: `None` once it ran out or its inviter's way speaks for
    // them no more, and without a yes whose way does not
    fn counts(mut self, st: &State, person: &Key, now: u64) -> Option<Invitation> {
        let speaks = |account: &Key, s: &Said| hex32(&s.by).is_ok_and(|by| signin::speaker_ok(&st.signin, &st.names, account, &by));
        if self.over(now) || !hex32(&self.account).is_ok_and(|a| speaks(&a, &self.said)) {
            return None;
        }
        self.yes = self.yes.filter(|y| speaks(person, y));
        Some(self)
    }

    /// The invitation if its inviter signed it with a way that speaks for them
    /// in `st`, with the yes if the person signed that so
    pub fn checked(mut self, owner: &Key, st: &State, record: &Key, person: &Key) -> Option<Invitation> {
        let signed = |say, account: &Key, s: &Said, about| {
            let mut sig = [0u8; 64];
            let Ok(by) = hex32(&s.by) else { return false };
            hex::decode_to_slice(&s.signature, &mut sig).is_ok()
                && signin::speaker_ok(&st.signin, &st.names, account, &by)
                && VerifyingKey::from_bytes(&by).is_ok_and(|k| {
                    k.verify_strict(&step_bytes(owner, record, person, say, &self.op, about, account, &by, s.at), &Signature::from_bytes(&sig)).is_ok()
                })
        };
        if !hex32(&self.account).is_ok_and(|a| signed(Say::Invite, &a, &self.said, About::Record(self.since))) {
            return None;
        }
        let yes = self.yes.as_ref().is_some_and(|y| signed(Say::Accept, person, y, About::Invitation(&self.said.signature)));
        self.yes = self.yes.filter(|_| yes);
        Some(self)
    }
}

/// Whether somebody is in an organisation: with a role, or reaching all of it.
/// Someone with parts of it only is a guest there, and is not asked
pub fn inside(a: &Access, k: &Key) -> bool {
    role_of(a, k).is_some() || allows(a, k, &Where::Everything, Rung::Read)
}

/// Whom `op` takes into an organisation, `a` being its record before and
/// `after` after
pub fn taken_in(a: &Access, after: &Access, op: &Op) -> Vec<Key> {
    let team = |t: &u64| after.teams.iter().filter(|x| x.id == *t).flat_map(|x| x.people.iter().copied()).collect();
    let named: BTreeSet<Key> = match op {
        Op::Add(k, _) | Op::Join(_, k) => [*k].into(),
        Op::Grant(g) if g.at == Where::Everything => match &g.who {
            Who::Person(k) => [*k].into(),
            Who::Team(t) => team(t),
        },
        _ => BTreeSet::new(),
    };
    named.into_iter().filter(|k| !inside(a, k) && inside(after, k)).collect()
}

/// From whom `op`, made by `by`, takes something they had in the record: a
/// role, a grant or a lower rung of it, a place in a team. `team` says who was
/// in one, `had` the level of the grant to the same at the same place
pub fn taken_from(team: &dyn Fn(u64) -> Vec<Key>, had: &dyn Fn(&Grant) -> u8, by: &Key, op: &Op) -> Vec<Key> {
    let to = |w: &Who| match w {
        Who::Person(k) => vec![*k],
        Who::Team(t) => team(*t),
    };
    match op {
        Op::Remove(k) | Op::Part(_, k) => vec![*k],
        Op::Leave => vec![*by],
        Op::DropTeam(t) => team(*t),
        Op::Ungrant(w, _) => to(w),
        Op::Grant(g) if had(g) > level(g.rung) => to(&g.who),
        _ => vec![],
    }
}

/// Whether anything was taken from `person` by a change after the first
/// `since` of a record: its invitation from then is none any more
pub fn taken_since(changes: &[Stored], since: u64, person: &Key) -> bool {
    let mut teams: BTreeSet<u64> = BTreeSet::new();
    let mut grants: BTreeMap<String, u8> = BTreeMap::new();
    let place = |w: &Who, at: &Where| format!("{}{}", who_json(w), where_json(at));
    for (n, s) in changes.iter().enumerate() {
        let (Ok(Parsed::Op(op)), Ok(by)) = (op_from(&s.change.op), hex32(&s.change.account)) else { continue };
        let team = |t: u64| if teams.contains(&t) { vec![*person] } else { vec![] };
        let had = |g: &Grant| grants.get(&place(&g.who, &g.at)).copied().unwrap_or(0);
        let taken = taken_from(&team, &had, &by, &op).contains(person);
        if taken && n as u64 >= since {
            return true;
        }
        match &op {
            Op::Join(t, k) if k == person => {
                teams.insert(*t);
            }
            Op::Part(t, k) if k == person => {
                teams.remove(t);
            }
            Op::Grant(g) => {
                grants.insert(place(&g.who, &g.at), level(g.rung));
            }
            Op::Ungrant(w, at) => {
                grants.remove(&place(w, at));
            }
            Op::Remove(_) | Op::Leave if taken => {
                teams.clear();
                let own = who_json(&Who::Person(*person)).to_string();
                grants.retain(|k, _| !k.starts_with(&own));
            }
            _ => {}
        }
    }
    false
}

// one change and another the same, whatever their text
fn same(a: &str, b: &Op) -> bool {
    let Ok(Parsed::Op(a)) = op_from(a) else { return false };
    match (&a, b) {
        (Op::Add(k, r), Op::Add(l, s)) => k == l && r == s,
        (Op::Join(t, k), Op::Join(u, l)) => t == u && k == l,
        (Op::Grant(g), Op::Grant(h)) => g.who == h.who && g.rung == h.rung && g.at == h.at,
        _ => false,
    }
}

pub fn stored_key(person: &Key, record: &Key) -> String {
    format!("{STORED}{}:{}", hex::encode(person), hex::encode(record))
}

pub fn mark_key(record: &Key, person: &Key) -> String {
    format!("{MARK}{}:{}", hex::encode(record), hex::encode(person))
}

pub fn yes_key(record: &Key) -> String {
    format!("{YES}{}", hex::encode(record))
}

fn no(why: &str) -> Failure {
    Failure::Access(why.into())
}

fn bad() -> Failure {
    Failure::Malformed(Malformed::Json)
}

// signed by a way that speaks for a member, now
#[allow(clippy::too_many_arguments)]
fn speaks(st: &State, holds: &[crate::held::Held], account: &Key, by: &Key, bytes: &[u8], signature: &str, at: u64, now: u64, power: signin::Power) -> Result<(), Failure> {
    let mut sig = [0u8; 64];
    hex::decode_to_slice(signature, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
    let key = VerifyingKey::from_bytes(by).map_err(|_| Failure::BadSignature)?;
    key.verify_strict(bytes, &Signature::from_bytes(&sig)).map_err(|_| Failure::BadSignature)?;
    if at.abs_diff(now) > AT_SLACK {
        return Err(Failure::SignIn(signin::SignInRefused::Replayed));
    }
    if !log::is_member(&st.names, account) || signin::find(&st.signin, account).is_none() || !signin::speaker_ok(&st.signin, &st.names, account, by) {
        return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
    }
    crate::held::permits(st, holds.iter(), account, by, power)
}

// the record after `account` made `op`, if it may
fn made(a: &Access, account: &Key, op: &Op, at: u64) -> Result<Access, Failure> {
    let mut after = a.clone();
    act(&mut after, account, op, at, &[]).map_err(|r| no(&format!("{r:?}")))?;
    Ok(after)
}

impl Writes {
    fn uninvite(&mut self, record: &Key, person: &Key) {
        self.delete.push(stored_key(person, record));
        self.delete.push(mark_key(record, person));
    }
}

impl Book {
    // whether storage is read for each answer (the object), not all held here
    fn lean(&self) -> bool {
        cfg!(target_arch = "wasm32") || self.reads
    }

    // the invitations that count of these (record, person), or a reply that
    // asks for them. On Cloudflare each was read for this answer and is not
    // kept after it
    fn invitations(&mut self, st: &State, of: &[(Key, Key)], now: u64) -> Result<Vec<Option<Invitation>>, Box<Reply>> {
        let keys: Vec<String> = of.iter().map(|(record, person)| stored_key(person, record)).collect();
        let kept = self.values(&keys)?;
        Ok(of.iter().zip(kept).map(|((_, person), v)| serde_json::from_str::<Invitation>(&v?).ok()?.counts(st, person, now)).collect())
    }

    // which of `records` somebody said yes to and is not in yet, or a reply
    // that asks for it
    pub(crate) fn said_yes(&mut self, records: &[Key]) -> Result<Vec<bool>, Box<Reply>> {
        let keys: Vec<String> = records.iter().map(yes_key).collect();
        Ok(self.values(&keys)?.into_iter().map(|v| v.is_some_and(|v| !v.is_empty())).collect())
    }

    fn values(&mut self, keys: &[String]) -> Result<Vec<Option<String>>, Box<Reply>> {
        let lean = self.lean();
        if lean {
            let need: Vec<String> = keys.iter().filter(|k| !self.cold.contains_key(*k)).cloned().collect();
            if !need.is_empty() {
                let mut r = Reply::json(Value::Null);
                r.need = need;
                return Err(Box::new(r));
            }
        }
        Ok(keys
            .iter()
            .map(|k| if lean { self.cold.remove(k) } else { self.cold.get(k).cloned() })
            .collect())
    }

    // the keys under `prefix`, or a reply that asks for them
    fn under(&mut self, prefix: &str) -> Result<Vec<String>, Box<Reply>> {
        if !self.lean() {
            return Ok(self.cold.range(prefix.to_string()..).take_while(|(k, _)| k.starts_with(prefix)).map(|(k, _)| k.clone()).collect());
        }
        match &self.listed {
            Some((p, keys)) if p == prefix => Ok(keys.clone()),
            _ => {
                let mut r = Reply::json(Value::Null);
                r.list = Some(prefix.to_string());
                Err(Box::new(r))
            }
        }
    }

    // natively what is written is what is read next
    fn wrote(&mut self, r: Reply) -> Reply {
        self.listed = None;
        if !self.lean() {
            self.cold.extend(r.writes.put.iter().map(|(k, v)| (k.clone(), v.clone())));
            for k in &r.writes.delete {
                self.cold.remove(k);
            }
        }
        r
    }

    #[allow(clippy::too_many_arguments)]
    /// Whether everybody `op`, made by `account`, takes into an organisation said yes to it: what
    /// goes with the change made, or a reply that asks for what is stored
    pub(crate) fn agreed(&mut self, st: &State, record: &Key, kind: Kind, before: &Access, after: &Access, account: &Key, op: &Op, now: u64) -> Result<Writes, Box<Result<Reply, Failure>>> {
        let mut w = Writes::default();
        if kind == Kind::Personal {
            return Ok(w);
        }
        let new: Vec<(Key, Key)> = taken_in(before, after, op).into_iter().map(|k| (*record, k)).collect();
        for ((_, k), i) in new.iter().zip(self.invitations(st, &new, now).map_err(|ask| Box::new(Ok(*ask)))?) {
            if !i.is_some_and(|i| i.yes.is_some() && same(&i.op, op)) {
                return Err(Box::new(Err(no("NotAccepted"))));
            }
            w.uninvite(record, k);
        }
        // an invitation from before something was taken from them is none any more
        let team = |t: u64| before.teams.iter().filter(|x| x.id == t).flat_map(|x| x.people.iter().copied()).collect();
        let had = |g: &Grant| before.grants.iter().find(|h| same_who(&h.who, &g.who) && same_where(&h.at, &g.at)).map_or(0, |h| level(h.rung));
        for k in taken_from(&team, &had, account, op) {
            w.uninvite(record, &k);
        }
        Ok(w)
    }

    /// `POST /v1/access/invite`: an invitation made, withdrawn or answered
    pub fn invite(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            record: String,
            person: String,
            say: Say,
            op: String,
            // of a new one, how many changes the record had
            #[serde(default)]
            since: u64,
            // of any other, the invitation's signature
            #[serde(default)]
            to: String,
            account: String,
            by: String,
            at: u64,
            signature: String,
        }
        if body.len() > OP_MAX * 2 + 1024 {
            return Err(bad());
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| bad())?;
        let key = |s: &str| hex32(s).map_err(Failure::Malformed);
        let (record, person, account, by) = (key(&r.record)?, key(&r.person)?, key(&r.account)?, key(&r.by)?);
        let theirs = matches!(r.say, Say::Accept | Say::Decline);
        let power = if matches!(r.say, Say::Invite | Say::Accept) { signin::Power::Grant } else { signin::Power::Remove };
        let about = if r.say == Say::Invite { About::Record(r.since) } else { About::Invitation(&r.to) };
        speaks(st, holds, &account, &by, &step_bytes(owner, &record, &person, r.say, &r.op, about, &account, &by, r.at), &r.signature, r.at, now, power)?;
        if theirs && account != person {
            return Err(no("NotAllowed"));
        }
        let Parsed::Op(op) = op_from(&r.op)? else { return Err(bad()) };
        if takes_back(&op) {
            return Err(bad());
        }
        // to who is not in the record, one that is not there and one that is
        // not theirs are answered alike
        let held = self.chains.get(&record).filter(|h| theirs || belongs(&h.access, &account)).cloned();
        let slot = stored_key(&person, &record);
        let mut out = Reply::json(json!({}));
        if r.say == Say::Invite {
            let h = held.ok_or_else(|| no("NotHolder"))?;
            // to the record as it is, as a change is made to it
            if r.since != h.len {
                return Err(no("Index"));
            }
            let after = made(&h.access, &account, &op, now)?;
            if h.create.kind == Kind::Personal || h.quarantined || !taken_in(&h.access, &after, &op).contains(&person) {
                return Err(no("NotAllowed"));
            }
            if !log::is_member(&st.names, &person) {
                return Err(Failure::Refused(log::Refused::NoAccount));
            }
            let marks = match self.under(&format!("{MARK}{}:", hex::encode(record))) {
                Ok(m) => m,
                Err(ask) => return Ok(*ask),
            };
            let was = match self.invitations(st, &[(record, person)], now) {
                Ok(mut v) => v.pop().flatten(),
                Err(ask) => return Ok(*ask),
            };
            // asked again for the same by the same way, one still good stands,
            // its yes too
            if was.as_ref().is_some_and(|i| same(&i.op, &op) && i.said.by == r.by) {
                return Ok(self.wrote(out));
            }
            let mark = mark_key(&record, &person);
            if !marks.contains(&mark) && marks.len() >= WAITING {
                self.listed = None;
                return Err(no("Full"));
            }
            let said = Said { by: r.by, at: r.at, signature: r.signature };
            let i = Invitation { op: r.op, account: r.account, said, since: r.since, at: now, yes: None };
            out.writes.put.insert(slot, serde_json::to_string(&i).map_err(|_| bad())?);
            out.writes.put.insert(mark, "1".into());
            return Ok(self.wrote(out));
        }
        let was = match self.invitations(st, &[(record, person)], now) {
            Ok(mut v) => v.pop().flatten(),
            Err(ask) => return Ok(*ask),
        };
        let mut i = was.filter(|i| i.said.signature == r.to && i.op == r.op).ok_or_else(|| no("NoInvitation"))?;
        match r.say {
            Say::Accept => {
                i.yes = Some(Said { by: r.by, at: r.at, signature: r.signature });
                out.writes.put.insert(yes_key(&record), "1".into());
                out.writes.put.insert(slot, serde_json::to_string(&i).map_err(|_| bad())?);
            }
            Say::Withdraw => {
                // by who may still make the change, or who invited
                let h = held.ok_or_else(|| no("NotHolder"))?;
                if i.account != r.account {
                    made(&h.access, &account, &op, now)?;
                }
                out.writes.uninvite(&record, &person);
            }
            _ => out.writes.uninvite(&record, &person),
        }
        Ok(self.wrote(out))
    }

    /// `POST /v1/access/invited`: a record's invitations, to who may make
    /// the change each is to; without a record the account's own
    pub fn invited(&mut self, owner: &Key, st: &State, holds: &[crate::held::Held], body: &[u8], now: u64) -> Result<Reply, Failure> {
        #[derive(Deserialize)]
        struct Req {
            #[serde(default)]
            record: Option<String>,
            account: String,
            by: String,
            at: u64,
            signature: String,
        }
        let r: Req = serde_json::from_slice(body).map_err(|_| bad())?;
        let key = |s: &str| hex32(s).map_err(Failure::Malformed);
        let (account, by) = (key(&r.account)?, key(&r.by)?);
        let record = r.record.as_deref().map(key).transpose()?;
        speaks(st, holds, &account, &by, &read_bytes(owner, record.as_ref(), &account, &by, r.at), &r.signature, r.at, now, signin::Power::Use)?;
        let held = match &record {
            Some(id) => Some(self.chains.get(id).filter(|h| belongs(&h.access, &account)).cloned().ok_or_else(|| no("NotHolder"))?),
            None => None,
        };
        let prefix = match &record {
            Some(id) => format!("{MARK}{}:", hex::encode(id)),
            None => format!("{STORED}{}:", hex::encode(account)),
        };
        let keys = match self.under(&prefix) {
            Ok(k) => k,
            Err(ask) => return Ok(*ask),
        };
        let mut out = Reply::json(Value::Null);
        let mut of: Vec<(Key, Key)> = Vec::new();
        for other in keys.iter().filter_map(|k| hex32(k.strip_prefix(&prefix)?).ok()) {
            let (rec, person) = record.map_or((other, account), |id| (id, other));
            // of an account or a record that is gone
            if !log::is_member(&st.names, &person) || !self.index.contains_key(&rec) {
                out.writes.uninvite(&rec, &person);
            } else if of.len() < if record.is_some() { WAITING } else { LISTED } {
                of.push((rec, person));
            }
        }
        let found = match self.invitations(st, &of, now) {
            Ok(f) => f,
            Err(ask) => return Ok(*ask),
        };
        let mut list = Vec::new();
        let mut yes = false;
        for ((rec, person), i) in of.iter().zip(found) {
            let (Some(i), Some(ix)) = (i, self.index.get(rec)) else {
                out.writes.uninvite(rec, person);
                continue;
            };
            yes |= i.yes.is_some();
            if let Some(h) = &held {
                let may = matches!(op_from(&i.op), Ok(Parsed::Op(op)) if made(&h.access, &account, &op, now).is_ok());
                if !may && i.account != r.account {
                    continue;
                }
            }
            list.push(json!({
                "record": hex::encode(rec), "whose": hex::encode(ix.whose), "kind": crate::orgs::kind_name(ix.kind),
                "person": hex::encode(person), "invitation": i,
            }));
        }
        // nobody left who said yes: said no longer
        if let Some(id) = record.filter(|_| !yes) {
            out.writes.delete.push(yes_key(&id));
        }
        out.body = json!(list).to_string();
        Ok(self.wrote(out))
    }

    /// An erased account's invitations (closing.rs), its own record's too:
    /// what the caller deletes. The marks other records have of it go when
    /// they are next listed
    pub(crate) fn forget_invited(&mut self, owner: &Key, account: &Key, w: &mut Writes) {
        for p in [format!("{STORED}{}:", hex::encode(account)), format!("{MARK}{}:", hex::encode(record_id(owner, account))), yes_key(&record_id(owner, account))] {
            self.cold.retain(|k, _| !k.starts_with(&p));
            w.delete_prefix.push(p);
        }
    }
}

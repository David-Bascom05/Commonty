//! What a key is, and whether it may. Pure.

use crate::level::Level;
use crate::services::{action, service, ActionDef, At, ServiceDef};
use commonty_accounts_core::access::{allows, Access, Thing, Where};
use commonty_accounts_core::log::Key;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// How long a key lives unless its maker chooses otherwise.
pub const DEFAULT_LIFE: u64 = 30 * 24 * 60 * 60;
/// The longest. No key lives for ever.
pub const MAX_LIFE: u64 = 366 * 24 * 60 * 60;
/// How far a checker's clock may be behind the maker's.
pub const SKEW: u64 = 5 * 60;
pub const MAX_NAME: usize = 64;
pub const MAX_REACH: usize = 32;
pub const MAX_PARTS: usize = 32;
pub const MAX_PATTERN: usize = 1024;
pub const MAX_NETS: usize = 32;

/// One thing a key reaches, and which parts of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reach {
    /// A declared service's id.
    pub service: String,
    pub thing: Thing,
    /// A whole name, or a start followed by `*` (`*` alone is all). None: no
    /// part, so only what is asked of the thing as a whole.
    pub parts: Vec<String>,
    /// What is done unasked here, where that is not the key's own level: a
    /// key for two services may ask in one and not in the other. A build
    /// from before this refuses the whole list, and widens nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
}

/// A range of client addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Net {
    pub ip: IpAddr,
    pub bits: u8,
}

impl Net {
    pub fn well_formed(&self) -> bool {
        self.bits <= if self.ip.is_ipv4() { 32 } else { 128 }
    }

    pub fn holds(&self, addr: IpAddr) -> bool {
        fn same(a: &[u8], b: &[u8], bits: usize) -> bool {
            let whole = bits / 8;
            bits <= a.len() * 8
                && a[..whole] == b[..whole]
                && (bits % 8 == 0 || (a[whole] ^ b[whole]) >> (8 - bits % 8) == 0)
        }
        // an IPv4 client of a dual-stack socket
        match (self.ip, addr.to_canonical()) {
            (IpAddr::V4(n), IpAddr::V4(a)) => same(&n.octets(), &a.octets(), self.bits.into()),
            (IpAddr::V6(n), IpAddr::V6(a)) => same(&n.octets(), &a.octets(), self.bits.into()),
            _ => false,
        }
    }
}

/// What a key may do: nothing that is not named here. It is never edited; a
/// key with other powers is a new key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    /// What the maker calls it.
    pub name: String,
    pub reach: Vec<Reach>,
    /// Actions' ids, in order.
    pub actions: Vec<String>,
    /// Which of them are done unasked (cli.md, Levels), where what is reached
    /// has no level of its own: never less careful than any that has.
    pub level: Level,
    /// Where the level says ask: refuse instead, for a key whose holder
    /// should never put a question to the person.
    pub no_asking: bool,
    pub made: u64,
    /// The first second it no longer works.
    pub ends: u64,
    /// Where requests may come from; empty is anywhere.
    pub from: Vec<Net>,
    /// Bytes its writes may hold at once. Zero stores nothing.
    pub max_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Malformed {
    Name,
    Reach,
    Actions,
    Level,
    Life,
    From,
}

fn sorted(v: &[String]) -> bool {
    v.windows(2).all(|w| w[0] < w[1])
}

fn pattern_ok(p: &str) -> bool {
    !p.is_empty() && p.len() <= MAX_PATTERN && !p.as_bytes()[..p.len() - 1].contains(&b'*')
}

/// What a new key gets in one service: one form's answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub reach: Vec<Reach>,
    pub actions: Vec<String>,
    pub level: Level,
    pub max_bytes: u64,
}

impl Grant {
    /// One key of these parts, each held to its own level.
    pub fn of(name: &str, parts: Vec<Part>, life: u64, now: u64) -> Grant {
        let level = parts.iter().map(|p| p.level).min().unwrap_or(Level::Ask);
        let differ = parts.iter().any(|p| p.level != level);
        let mut actions: Vec<String> = parts.iter().flat_map(|p| p.actions.clone()).collect();
        actions.sort();
        Grant {
            name: name.into(),
            actions,
            level,
            no_asking: false,
            made: now,
            ends: now.saturating_add(life),
            from: Vec::new(),
            max_bytes: parts.iter().map(|p| p.max_bytes).max().unwrap_or(0),
            reach: parts
                .into_iter()
                .flat_map(|p| p.reach.into_iter().map(move |r| Reach { level: differ.then_some(p.level), ..r }))
                .collect(),
        }
    }

    /// Whether it names `thing` of `service`.
    pub fn names(&self, service: &str, thing: &Thing) -> bool {
        self.reach.iter().any(|r| r.service == service && r.thing == *thing)
    }

    /// Without `thing`, and without the actions that then reach nothing.
    /// None: nothing is left of it.
    pub(crate) fn without(&self, service: &str, thing: &Thing) -> Option<Grant> {
        let mut left = self.clone();
        left.reach.retain(|r| r.service != service || r.thing != *thing);
        left.actions.retain(|id| action(id).is_some_and(|(s, _)| left.reach.iter().any(|r| r.service == s.id)));
        (!left.reach.is_empty() && !left.actions.is_empty()).then_some(left)
    }

    /// Whether it may be made. An action or service this build does not know
    /// is refused, never ignored.
    pub fn check(&self) -> Result<(), Malformed> {
        if self.name.trim().is_empty() || self.name.len() > MAX_NAME || self.name.chars().any(char::is_control) {
            return Err(Malformed::Name);
        }
        let reach_fine = |r: &Reach| {
            service(&r.service).is_some() && r.parts.len() <= MAX_PARTS && r.parts.iter().all(|p| pattern_ok(p))
        };
        if self.reach.is_empty() || self.reach.len() > MAX_REACH || !self.reach.iter().all(reach_fine) {
            return Err(Malformed::Reach);
        }
        let reached = |id: &String| {
            action(id).is_some_and(|(s, _)| self.reach.iter().any(|r| r.service == s.id))
        };
        if self.actions.is_empty()
            || !sorted(&self.actions)
            || !self.actions.iter().all(reached)
        {
            return Err(Malformed::Actions);
        }
        if self.reach.iter().any(|r| r.level.is_some_and(|l| l < self.level)) {
            return Err(Malformed::Level);
        }
        if self.ends <= self.made || self.ends - self.made > MAX_LIFE {
            return Err(Malformed::Life);
        }
        if self.from.len() > MAX_NETS || self.from.iter().any(|n| !n.well_formed()) {
            return Err(Malformed::From);
        }
        Ok(())
    }
}

/// How the access rules know the maker, as of now.
#[derive(Clone, Copy)]
pub enum Maker<'a> {
    /// The thing is in an access record: its rules decide.
    Record(&'a Access, &'a Key),
    /// The maker's own, unshared, and the maker is a member now.
    Own,
    /// Not a member any more: removed, left, closed.
    Gone,
}

/// What is asked.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub service: &'a ServiceDef,
    pub action: &'a ActionDef,
    pub thing: &'a Thing,
    /// The object's or branch's name, or the listing's start; "" for the
    /// thing as a whole.
    pub part: &'a str,
    /// Bytes it would store, and of those it replaces that this key wrote.
    pub adds: u64,
    pub frees: u64,
}

/// What the checker knows.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    pub time: u64,
    /// The client's own address, where the checker sees it. A relay's or a
    /// tunnel's word is not it.
    pub addr: Option<IpAddr>,
    pub maker: Maker<'a>,
    /// Bytes of live objects this key wrote.
    pub stored: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The maker may not do this (any more).
    Maker,
    Ended,
    Address,
    Action,
    Reach,
    /// A change by a key that only reads, or a step to ask about by a key
    /// that may not ask.
    Level,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Put it to the person; silence is no.
    Ask,
}

/// Whether this key may do this, now: the access rules for its maker first,
/// then the key's own limits. Ok says whether the person is to be asked.
pub fn decide(grant: &Grant, req: &Request, now: &Now) -> Result<Verdict, Refused> {
    let maker_may = match now.maker {
        Maker::Record(record, account) => req
            .service
            .access
            .is_some_and(|s| allows(record, account, &Where::Thing(s, *req.thing), req.action.needs)),
        Maker::Own => true,
        Maker::Gone => false,
    };
    if !maker_may {
        return Err(Refused::Maker);
    }
    if now.time >= grant.ends || now.time < grant.made.saturating_sub(SKEW) {
        return Err(Refused::Ended);
    }
    if !grant.from.is_empty() && !now.addr.is_some_and(|a| grant.from.iter().any(|n| n.holds(a))) {
        return Err(Refused::Address);
    }
    if !grant.actions.iter().any(|a| a == req.action.id) || !req.service.actions.contains(req.action) {
        return Err(Refused::Action);
    }
    // of several that match, the most careful
    let levels: Vec<Level> = grant.reach.iter().filter(|r| reaches(r, req)).map(|r| r.level.unwrap_or(grant.level)).collect();
    if levels.is_empty() {
        return Err(Refused::Reach);
    }
    let asks = levels.iter().any(|l| l.asks(req.action.risky));
    if levels.iter().any(|l| !l.permits(req.action.writes)) || (asks && grant.no_asking) {
        return Err(Refused::Level);
    }
    if req.action.stores && req.adds > 0 && now.stored.saturating_sub(req.frees).saturating_add(req.adds) > grant.max_bytes {
        return Err(Refused::Full);
    }
    Ok(if asks { Verdict::Ask } else { Verdict::Allow })
}

fn reaches(reach: &Reach, req: &Request) -> bool {
    if reach.service != req.service.id || reach.thing != *req.thing {
        return false;
    }
    let covers = |pattern: &String| match pattern.strip_suffix('*') {
        Some(start) => req.part.starts_with(start),
        // a listing under a whole name would show its longer neighbours
        None => req.action.at == At::Part && pattern == req.part,
    };
    match req.action.at {
        At::Thing => true,
        At::Part | At::Under => reach.parts.iter().any(covers),
    }
}

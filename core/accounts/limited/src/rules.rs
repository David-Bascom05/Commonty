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
    /// Which of them are done unasked (cli.md, Levels).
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
    /// A CI job's key: the run it belongs to. It is shown under that run, not
    /// among its maker's own, and lets no program in
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Malformed {
    Name,
    Reach,
    Actions,
    Life,
    From,
}

fn sorted(v: &[String]) -> bool {
    v.windows(2).all(|w| w[0] < w[1])
}

fn pattern_ok(p: &str) -> bool {
    !p.is_empty() && p.len() <= MAX_PATTERN && !p.as_bytes()[..p.len() - 1].contains(&b'*')
}

impl Grant {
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
    if !grant.reach.iter().any(|r| reaches(r, req)) {
        return Err(Refused::Reach);
    }
    let asks = grant.level.asks(req.action.risky);
    if !grant.level.permits(req.action.writes) || (asks && grant.no_asking) {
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

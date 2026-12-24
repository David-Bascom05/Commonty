//! The one door a key comes through. A service's own functions take a
//! [`Permit`], which nothing else makes, so code that forgets to check a key
//! has nothing to call them with.

use crate::list::{KeyList, Seen, Stale};
use crate::rules::{decide, Now, Refused, Request, Verdict};
use crate::services::{Actions, Place};
use crate::space::SpaceKeys;
use commonty_accounts_core::access::Thing;

/// Proof that a key may do one thing now.
#[derive(Debug)]
pub struct Permit<A> {
    key: String,
    action: A,
    thing: Thing,
    part: String,
}

impl<A: Actions> Permit<A> {
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn action(&self) -> A {
        self.action
    }
    pub fn thing(&self) -> &Thing {
        &self.thing
    }
    pub fn part(&self) -> &str {
        &self.part
    }
}

#[derive(Debug)]
pub enum Answer<A> {
    Go(Permit<A>),
    /// Put the question to the person; on a yes, the permit is theirs to take
    /// up with [`Pending::approved`]. A checker that cannot ask refuses.
    Ask(Pending<A>),
}

#[derive(Debug)]
pub struct Pending<A>(Permit<A>);

impl<A> Pending<A> {
    pub fn approved(self) -> Permit<A> {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// The list may not be acted on: ask for its head again.
    Stale(Stale),
    /// This service takes no keys here.
    NotServed,
    Unknown,
    /// The space the thing is in does not let this key in.
    Space,
    Refused(Refused),
}

/// What a checker holds: the maker's list and the last head it was told.
pub struct Checker<'a> {
    pub place: Place,
    pub list: &'a KeyList,
    pub seen: &'a Seen,
    /// For a thing in a shared space, that space's word on keys, and the
    /// maker's account.
    pub space: Option<(&'a SpaceKeys, [u8; 32])>,
}

/// What is asked, by the key with this id, which the caller has authenticated.
pub struct Ask<'a, A> {
    pub key: &'a str,
    pub action: A,
    pub thing: Thing,
    pub part: &'a str,
    pub adds: u64,
    pub frees: u64,
}

pub fn check<A: Actions>(checker: &Checker, ask: &Ask<A>, now: &Now) -> Result<Answer<A>, No> {
    let service = A::SERVICE;
    if !service.served || !service.places.contains(&checker.place) {
        return Err(No::NotServed);
    }
    checker.seen.current(checker.list, now.time).map_err(No::Stale)?;
    let entry = checker.list.keys.get(ask.key).ok_or(No::Unknown)?;
    if checker.space.is_some_and(|(space, member)| !space.lets(ask.key, &member)) {
        return Err(No::Space);
    }
    let req = Request {
        service,
        action: ask.action.def(),
        thing: &ask.thing,
        part: ask.part,
        adds: ask.adds,
        frees: ask.frees,
    };
    let now = Now { addr: now.addr.filter(|_| checker.place.sees_addresses()), ..*now };
    let verdict = decide(&entry.grant, &req, &now).map_err(No::Refused)?;
    let permit = Permit { key: ask.key.into(), action: ask.action, thing: ask.thing, part: ask.part.into() };
    Ok(match verdict {
        Verdict::Allow => Answer::Go(permit),
        Verdict::Ask => Answer::Ask(Pending(permit)),
    })
}

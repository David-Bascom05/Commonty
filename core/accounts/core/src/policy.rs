//! Operation-specific account sanctions. Authentication and key maintenance
//! remain possible during export; a deadline never restores write authority.
//! This module assumes its caller checked the current admin's signature and
//! ordered the transition atomically with every other policy transition.

use crate::log::{same_key, Key};

pub const EXPORT_SECONDS: u64 = 30 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    ReadExisting,
    ContentWrite,
    CredentialMaintenance,
    InternalRepair,
    JobSubmit,
    ManageContent,
    FleetParticipation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Active,
    Export { since: u64, deadline: u64 },
    Purged { since: u64, deadline: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub account: Key,
    pub revision: u64,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Ban { at: u64 },
    Extend { deadline: u64 },
    // A terminal ordered decision, not a timer or a cached permission. Once
    // accepted no extension may promise bytes whose deletion was authorized.
    Purge { at: u64 },
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub signer: Key,
    pub target: Key,
    // Exactly the next revision of this target's policy (not a loose high
    // water mark): an extension invalidates every earlier purge proposal.
    pub seq: u64,
    pub change: Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused { NotAdmin, Revision, Overflow, AlreadyBanned, NotBanned, Deadline, Purged }

pub fn current(policies: &[Policy], account: &Key) -> Policy {
    let mut i = 0;
    while i < policies.len() {
        if same_key(&policies[i].account, account) { return policies[i]; }
        i += 1;
    }
    Policy { account: *account, revision: 0, status: Status::Active }
}

pub fn allows(status: Status, purpose: Purpose, now: u64) -> bool {
    match status {
        Status::Active => true,
        Status::Export { since: _, deadline } => match purpose {
            Purpose::CredentialMaintenance => true,
            Purpose::ReadExisting | Purpose::InternalRepair => now < deadline,
            _ => false,
        },
        Status::Purged { .. } => matches!(purpose, Purpose::CredentialMaintenance),
    }
}

pub fn advance(old: Policy, seq: u64, change: Change, admin: bool) -> Result<Policy, Refused> {
    if !admin { return Err(Refused::NotAdmin); }
    let next = match old.revision.checked_add(1) { Some(n) => n, None => return Err(Refused::Overflow) };
    if seq != next { return Err(Refused::Revision); }
    let status = match old.status {
        Status::Purged { .. } => return Err(Refused::Purged),
        Status::Active => match change {
            Change::Ban { at } => {
                let deadline = match at.checked_add(EXPORT_SECONDS) { Some(n) => n, None => return Err(Refused::Overflow) };
                Status::Export { since: at, deadline }
            }
            _ => return Err(Refused::NotBanned),
        },
        Status::Export { since, deadline } => match change {
            Change::Ban { .. } => return Err(Refused::AlreadyBanned),
            Change::Extend { deadline: later } => {
                if later <= deadline { return Err(Refused::Deadline); }
                Status::Export { since, deadline: later }
            }
            Change::Purge { at } => {
                if at < deadline { return Err(Refused::Deadline); }
                Status::Purged { since, deadline }
            }
        },
    };
    Ok(Policy { account: old.account, revision: next, status })
}

pub fn apply(policies: &mut Vec<Policy>, entry: &Entry, admin: bool) -> Result<(), Refused> {
    let next = advance(current(policies, &entry.target), entry.seq, entry.change, admin)?;
    let mut i = 0;
    while i < policies.len() {
        if same_key(&policies[i].account, &entry.target) { policies[i] = next; return Ok(()); }
        i += 1;
    }
    policies.push(next);
    Ok(())
}

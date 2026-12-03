// Organisations (docs/design/accounts.md, Organisations): roles, who may do
// what, the family and work presets, and key epochs. An organisation's keys
// change whenever someone leaves, so `epoch` counts those changes and only
// current members are given the keys of the current epoch (MLS does the
// handing out; this is the rule it follows).

use crate::log::{same_key, Key};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    // deletes the organisation and manages members; may be several
    Owner,
    // changes members, roles and settings, owners included
    Admin,
    // reads and writes everything the organisation owns
    Member,
    // reads, changes nothing; holds read keys only and adds no storage
    Guest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageMode {
    // usage split equally across the members' limits
    Shared,
    // everything counts against the owners' limits
    Owners,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaving {
    // a leaving member's things go with them
    Go,
    // they stay with the organisation
    Stay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removers {
    // owners remove members (anyone may leave)
    Owners,
    // owners and admins remove members
    OwnersAndAdmins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub storage: StorageMode,
    pub leaving: Leaving,
    pub removers: Removers,
}

pub fn family() -> Settings {
    Settings {
        storage: StorageMode::Shared,
        leaving: Leaving::Go,
        removers: Removers::Owners,
    }
}

pub fn work() -> Settings {
    Settings {
        storage: StorageMode::Owners,
        leaving: Leaving::Stay,
        removers: Removers::OwnersAndAdmins,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Member {
    pub key: Key,
    pub role: Role,
}

#[derive(Clone, Debug)]
pub struct Org {
    pub members: Vec<Member>,
    pub epoch: u64,
    pub settings: Settings,
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
    // change anything the organisation owns
    Write,
    Add(Key, Role),
    SetRole(Key, Role),
    Remove(Key),
    // the actor leaves
    Leave,
    Configure(Settings),
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NotMember,
    NotAllowed,
    AlreadyMember,
    // an organisation always keeps an owner
    LastOwner,
    // the epoch counter is full
    Exhausted,
}

pub fn is_owner(r: Role) -> bool {
    matches!(r, Role::Owner)
}

pub fn is_manager(r: Role) -> bool {
    matches!(r, Role::Owner | Role::Admin)
}

pub fn may_write(r: Role) -> bool {
    !matches!(r, Role::Guest)
}

pub fn may_remove(actor: Role, s: &Settings) -> bool {
    match s.removers {
        Removers::Owners => is_owner(actor),
        Removers::OwnersAndAdmins => is_manager(actor),
    }
}

pub fn rank(r: Role) -> u8 {
    match r {
        Role::Owner => 3,
        Role::Admin => 2,
        Role::Member => 1,
        Role::Guest => 0,
    }
}

// Giving `target` (now `current`) the role `new`: only an owner makes, unmakes or
// hands over ownership, and nobody raises their own role.
pub fn may_assign(actor: Role, current: Role, new: Role, itself: bool) -> bool {
    if is_owner(new) && !is_owner(actor) {
        return false;
    }
    if is_owner(current) && !is_owner(actor) {
        return false;
    }
    if itself && rank(new) > rank(current) {
        return false;
    }
    true
}

// what a role may do, before looking at the members involved
pub fn may(actor: Role, op: &Op, s: &Settings) -> bool {
    match op {
        Op::Write => may_write(actor),
        Op::Add(_, _) => is_manager(actor),
        Op::SetRole(_, _) => is_manager(actor),
        Op::Remove(_) => may_remove(actor, s),
        Op::Leave => true,
        Op::Configure(_) => is_manager(actor),
        Op::Delete => is_owner(actor),
    }
}

pub fn new_org(owner: Key, settings: Settings) -> Org {
    let mut members = Vec::new();
    members.push(Member {
        key: owner,
        role: Role::Owner,
    });
    Org {
        members,
        epoch: 0,
        settings,
    }
}

pub fn member_of(members: &[Member], k: &Key) -> Option<usize> {
    let mut i = 0;
    while i < members.len() {
        if same_key(&members[i].key, k) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn owners(members: &[Member]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < members.len() {
        if is_owner(members[i].role) {
            n += 1;
        }
        i += 1;
    }
    n
}

fn member_is(m: &Member, k: &Key) -> bool {
    same_key(&m.key, k)
}

// the members without `k`, in order
fn without(members: &[Member], k: &Key) -> Vec<Member> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < members.len() {
        if !member_is(&members[i], k) {
            v.push(members[i]);
        }
        i += 1;
    }
    v
}

// whether removing member `i` (or changing it to a non-owner) leaves no owner
fn last_owner(members: &[Member], i: usize) -> bool {
    i < members.len() && is_owner(members[i].role) && owners(members) <= 1
}

fn drop_member(o: &mut Org, k: &Key) -> Result<(), Refused> {
    let e = match o.epoch.checked_add(1) {
        Some(e) => e,
        None => return Err(Refused::Exhausted),
    };
    o.members = without(&o.members, k);
    o.epoch = e;
    Ok(())
}

// one action by `actor`; refused actions change nothing
pub fn act(o: &mut Org, actor: &Key, op: &Op) -> Result<(), Refused> {
    let a = match member_of(&o.members, actor) {
        Some(a) => a,
        None => return Err(Refused::NotMember),
    };
    let role = o.members[a].role;
    if !may(role, op, &o.settings) {
        return Err(Refused::NotAllowed);
    }
    match op {
        Op::Write => Ok(()),
        Op::Delete => Ok(()),
        Op::Configure(s) => {
            o.settings = *s;
            Ok(())
        }
        Op::Add(k, r) => {
            if !matches!(member_of(&o.members, k), None) {
                return Err(Refused::AlreadyMember);
            }
            if is_owner(*r) && !is_owner(role) {
                return Err(Refused::NotAllowed);
            }
            o.members.push(Member { key: *k, role: *r });
            Ok(())
        }
        Op::SetRole(k, r) => {
            let t = match member_of(&o.members, k) {
                Some(t) => t,
                None => return Err(Refused::NotMember),
            };
            if !may_assign(role, o.members[t].role, *r, same_key(k, actor)) {
                return Err(Refused::NotAllowed);
            }
            if !is_owner(*r) && last_owner(&o.members, t) {
                return Err(Refused::LastOwner);
            }
            o.members[t].role = *r;
            Ok(())
        }
        Op::Remove(k) => {
            let t = match member_of(&o.members, k) {
                Some(t) => t,
                None => return Err(Refused::NotMember),
            };
            // only an owner removes an owner
            if is_owner(o.members[t].role) && !is_owner(role) {
                return Err(Refused::NotAllowed);
            }
            if last_owner(&o.members, t) {
                return Err(Refused::LastOwner);
            }
            drop_member(o, k)
        }
        Op::Leave => {
            if last_owner(&o.members, a) {
                return Err(Refused::LastOwner);
            }
            drop_member(o, actor)
        }
    }
}

// the epoch whose keys this key may be given: current members only
pub fn keys_for(o: &Org, k: &Key) -> Option<u64> {
    match member_of(&o.members, k) {
        Some(_) => Some(o.epoch),
        None => None,
    }
}

// whether a member's own things leave with them
pub fn things_leave(s: &Settings) -> bool {
    matches!(s.leaving, Leaving::Go)
}

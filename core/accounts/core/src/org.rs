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
    // the apps hidden in the organisation's space, one bit each
    // (app/core's apps.rs); hiding grants and takes away nothing
    pub hidden: u8,
}

pub fn family() -> Settings {
    Settings {
        storage: StorageMode::Shared,
        leaving: Leaving::Go,
        removers: Removers::Owners,
        hidden: 0,
    }
}

pub fn work() -> Settings {
    Settings {
        storage: StorageMode::Owners,
        leaving: Leaving::Stay,
        removers: Removers::OwnersAndAdmins,
        hidden: 0,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Member {
    pub key: Key,
    pub role: Role,
    // log time the member got its current role: the oldest admin succeeds first
    pub since: u64,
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
    // nobody active may take ownership over: the organisation closes
    NoSuccessor,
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

pub fn new_org(owner: Key, settings: Settings, now: u64) -> Org {
    let mut members = Vec::new();
    members.push(Member {
        key: owner,
        role: Role::Owner,
        since: now,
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

// one action by `actor` at log time `now`; refused actions change nothing
pub fn act(o: &mut Org, actor: &Key, op: &Op, now: u64) -> Result<(), Refused> {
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
            o.members.push(Member {
                key: *k,
                role: *r,
                since: now,
            });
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
            if rank(o.members[t].role) != rank(*r) {
                o.members[t].role = *r;
                o.members[t].since = now;
            }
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

// Write authority: a write is accepted when its signer's own key is on the writers
// list, the members whose role writes. Demoting to guest takes a key off the list at
// once; no shared key changes for that, only `epoch` (read keys) when someone leaves.
pub fn accepts_write(o: &Org, k: &Key) -> bool {
    match member_of(&o.members, k) {
        Some(i) => may_write(o.members[i].role),
        None => false,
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

// Succession (docs/design/accounts.md, Organisations): when no owner is active any
// more (closed, or not seen for a year), ownership passes to the active admin who has
// been one longest; with none, to the active member who has been one longest; never
// to a guest. `seen[i]` is member i's account's last heartbeat in the names log (a
// closed account: 0); a member without an entry counts as inactive. Ties go to the
// member listed first.

pub const ACTIVE_FOR: u64 = 365 * 24 * 60 * 60;

pub fn active(seen: u64, now: u64) -> bool {
    match seen.checked_add(ACTIVE_FOR) {
        Some(t) => t > now,
        None => true,
    }
}

fn active_at(seen: &[u64], i: usize, now: u64) -> bool {
    i < seen.len() && active(seen[i], now)
}

// the active member of this rank who has held it longest
pub fn oldest_active(members: &[Member], seen: &[u64], want: Role, now: u64) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut i = 0;
    while i < members.len() {
        if rank(members[i].role) == rank(want) && active_at(seen, i, now) {
            best = match best {
                None => Some(i),
                Some(b) => {
                    if b < members.len() && members[i].since < members[b].since {
                        Some(i)
                    } else {
                        Some(b)
                    }
                }
            };
        }
        i += 1;
    }
    best
}

pub fn successor(members: &[Member], seen: &[u64], now: u64) -> Option<usize> {
    match oldest_active(members, seen, Role::Admin, now) {
        Some(i) => Some(i),
        None => oldest_active(members, seen, Role::Member, now),
    }
}

pub fn has_active_owner(members: &[Member], seen: &[u64], now: u64) -> bool {
    let mut i = 0;
    while i < members.len() {
        if is_owner(members[i].role) && active_at(seen, i, now) {
            return true;
        }
        i += 1;
    }
    false
}

// inactive owners step down to members; they keep their keys
fn retire_owners(members: &mut Vec<Member>, seen: &[u64], now: u64) {
    let mut i = 0;
    while i < members.len() {
        if is_owner(members[i].role) && !active_at(seen, i, now) {
            members[i].role = Role::Member;
            members[i].since = now;
        }
        i += 1;
    }
}

// Hands ownership on when no owner is active. Refused while an owner is active;
// `NoSuccessor` means the organisation closes as an account does.
pub fn succeed(o: &mut Org, seen: &[u64], now: u64) -> Result<usize, Refused> {
    if has_active_owner(&o.members, seen, now) {
        return Err(Refused::NotAllowed);
    }
    let i = match successor(&o.members, seen, now) {
        Some(i) => i,
        None => return Err(Refused::NoSuccessor),
    };
    retire_owners(&mut o.members, seen, now);
    if i < o.members.len() {
        o.members[i].role = Role::Owner;
        o.members[i].since = now;
    }
    Ok(i)
}

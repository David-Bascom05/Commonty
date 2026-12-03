// The names log (docs/design/accounts.md, Who joins and Names): an
// append-only list of signed entries, and the state it builds. Signatures are
// checked outside; an `Entry` here is a fact "signed by `signer`". The same
// `apply` runs in the Worker and in every client that replays the log, so a
// Worker that lies can drop, delay or reorder entries but never make one that
// gives a name to a key that did not sign for it.

use crate::name::{same, valid, Name};

pub type Key = [u8; 32];

#[derive(Clone, Debug)]
pub struct Account {
    pub key: Key,
    pub name: Name,
    // earlier names: still this account's, so links redirect and nobody else
    // can take them
    pub old: Vec<Name>,
    pub admin: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Counter {
    pub key: Key,
    pub last: u64,
}

// `by` (a member) asks that `key` be invited
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub by: Key,
    pub key: Key,
}

#[derive(Clone, Debug)]
pub struct Names {
    // the fleet's owner: approves admins, and claims the first name
    pub owner: Key,
    pub accounts: Vec<Account>,
    pub invited: Vec<Key>,
    pub requests: Vec<Request>,
    pub proposed: Vec<Key>,
    // the highest sequence number each key has used
    pub counters: Vec<Counter>,
}

#[derive(Clone, Debug)]
pub enum Action {
    // signer takes a name: invited (or the owner), and no account yet
    Claim(Name),
    // signer's account changes name; the old one stays its own
    Rename(Name),
    // an admin lets this key claim a name
    Invite(Key),
    // a member asks for this key to be invited
    RequestInvite(Key),
    // an admin proposes this account as an admin
    ProposeAdmin(Key),
    // the fleet's owner approves a proposed admin
    ApproveAdmin(Key),
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub signer: Key,
    pub seq: u64,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    // the sequence number is not above the signer's last one
    Replayed,
    BadName,
    NameHeld,
    NotInvited,
    HasAccount,
    NoAccount,
    NotAdmin,
    NotOwner,
    NotProposed,
    AlreadyAdmin,
    AlreadyInvited,
    AlreadyRequested,
    SameName,
}

pub fn new_names(owner: Key) -> Names {
    Names {
        owner,
        accounts: Vec::new(),
        invited: Vec::new(),
        requests: Vec::new(),
        proposed: Vec::new(),
        counters: Vec::new(),
    }
}

pub fn same_key(a: &Key, b: &Key) -> bool {
    let mut i = 0;
    while i < 32 {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub fn contains_key(v: &[Key], k: &Key) -> bool {
    let mut i = 0;
    while i < v.len() {
        if same_key(&v[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

fn in_names(v: &[Name], n: &[u8]) -> bool {
    let mut i = 0;
    while i < v.len() {
        if same(v[i].bytes(), n) {
            return true;
        }
        i += 1;
    }
    false
}

// the account's current name or one of its earlier ones
pub fn holds(a: &Account, n: &[u8]) -> bool {
    same(a.name.bytes(), n) || in_names(&a.old, n)
}

// which account holds the name, if any
pub fn holder(accounts: &[Account], n: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < accounts.len() {
        if holds(&accounts[i], n) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn account_of(accounts: &[Account], k: &Key) -> Option<usize> {
    let mut i = 0;
    while i < accounts.len() {
        if same_key(&accounts[i].key, k) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn last_seq(counters: &[Counter], k: &Key) -> u64 {
    let mut i = 0;
    while i < counters.len() {
        if same_key(&counters[i].key, k) {
            return counters[i].last;
        }
        i += 1;
    }
    0
}

fn requested(v: &[Request], k: &Key) -> bool {
    let mut i = 0;
    while i < v.len() {
        if same_key(&v[i].key, k) {
            return true;
        }
        i += 1;
    }
    false
}

// the owner's key, or an admin's account
pub fn is_admin(s: &Names, k: &Key) -> bool {
    if same_key(&s.owner, k) {
        return true;
    }
    match account_of(&s.accounts, k) {
        Some(i) => s.accounts[i].admin,
        None => false,
    }
}

fn check_claim(s: &Names, signer: &Key, n: &Name) -> Result<(), Refused> {
    if !valid(n.bytes()) {
        return Err(Refused::BadName);
    }
    if !matches!(account_of(&s.accounts, signer), None) {
        return Err(Refused::HasAccount);
    }
    if !same_key(&s.owner, signer) && !contains_key(&s.invited, signer) {
        return Err(Refused::NotInvited);
    }
    if !matches!(holder(&s.accounts, n.bytes()), None) {
        return Err(Refused::NameHeld);
    }
    Ok(())
}

fn check_rename(s: &Names, signer: &Key, n: &Name) -> Result<(), Refused> {
    if !valid(n.bytes()) {
        return Err(Refused::BadName);
    }
    let a = match account_of(&s.accounts, signer) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if same(s.accounts[a].name.bytes(), n.bytes()) {
        return Err(Refused::SameName);
    }
    match holder(&s.accounts, n.bytes()) {
        Some(h) => {
            if h != a {
                return Err(Refused::NameHeld);
            }
        }
        None => {}
    }
    Ok(())
}

fn check_invite(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    if !matches!(account_of(&s.accounts, k), None) {
        return Err(Refused::HasAccount);
    }
    if contains_key(&s.invited, k) {
        return Err(Refused::AlreadyInvited);
    }
    Ok(())
}

fn check_request(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if matches!(account_of(&s.accounts, signer), None) {
        return Err(Refused::NoAccount);
    }
    if !matches!(account_of(&s.accounts, k), None) {
        return Err(Refused::HasAccount);
    }
    if contains_key(&s.invited, k) {
        return Err(Refused::AlreadyInvited);
    }
    if requested(&s.requests, k) {
        return Err(Refused::AlreadyRequested);
    }
    Ok(())
}

fn check_propose(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !is_admin(s, signer) {
        return Err(Refused::NotAdmin);
    }
    let a = match account_of(&s.accounts, k) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if s.accounts[a].admin {
        return Err(Refused::AlreadyAdmin);
    }
    if contains_key(&s.proposed, k) {
        return Err(Refused::AlreadyRequested);
    }
    Ok(())
}

fn check_approve(s: &Names, signer: &Key, k: &Key) -> Result<(), Refused> {
    if !same_key(&s.owner, signer) {
        return Err(Refused::NotOwner);
    }
    let a = match account_of(&s.accounts, k) {
        Some(a) => a,
        None => return Err(Refused::NoAccount),
    };
    if s.accounts[a].admin {
        return Err(Refused::AlreadyAdmin);
    }
    if !contains_key(&s.proposed, k) {
        return Err(Refused::NotProposed);
    }
    Ok(())
}

// whether the entry may be applied: replay first, then the action's own rules
pub fn check(s: &Names, e: &Entry) -> Result<(), Refused> {
    if e.seq <= last_seq(&s.counters, &e.signer) {
        return Err(Refused::Replayed);
    }
    match &e.action {
        Action::Claim(n) => check_claim(s, &e.signer, n),
        Action::Rename(n) => check_rename(s, &e.signer, n),
        Action::Invite(k) => check_invite(s, &e.signer, k),
        Action::RequestInvite(k) => check_request(s, &e.signer, k),
        Action::ProposeAdmin(k) => check_propose(s, &e.signer, k),
        Action::ApproveAdmin(k) => check_approve(s, &e.signer, k),
    }
}

fn set_seq(counters: &mut Vec<Counter>, k: &Key, seq: u64) {
    let mut i = 0;
    while i < counters.len() {
        if same_key(&counters[i].key, k) {
            counters[i].last = seq;
            return;
        }
        i += 1;
    }
    counters.push(Counter { key: *k, last: seq });
}

fn rename_account(accounts: &mut Vec<Account>, a: usize, n: &Name) {
    if a < accounts.len() {
        let was = accounts[a].name.clone();
        accounts[a].old.push(was);
        accounts[a].name = n.clone();
    }
}

fn make_admin(accounts: &mut Vec<Account>, a: usize) {
    if a < accounts.len() {
        accounts[a].admin = true;
    }
}

// what an entry `check` allowed does; it changes nothing outside the action
fn effect(s: &mut Names, e: &Entry) {
    match &e.action {
        Action::Claim(n) => {
            let admin = same_key(&s.owner, &e.signer);
            s.accounts.push(Account {
                key: e.signer,
                name: n.clone(),
                old: Vec::new(),
                admin,
            });
        }
        Action::Rename(n) => match account_of(&s.accounts, &e.signer) {
            Some(a) => rename_account(&mut s.accounts, a, n),
            None => {}
        },
        Action::Invite(k) => s.invited.push(*k),
        Action::RequestInvite(k) => s.requests.push(Request {
            by: e.signer,
            key: *k,
        }),
        Action::ProposeAdmin(k) => s.proposed.push(*k),
        Action::ApproveAdmin(k) => match account_of(&s.accounts, k) {
            Some(a) => make_admin(&mut s.accounts, a),
            None => {}
        },
    }
}

// apply one entry, or change nothing and say why not
pub fn apply(s: &mut Names, e: &Entry) -> Result<(), Refused> {
    check(s, e)?;
    effect(s, e);
    set_seq(&mut s.counters, &e.signer, e.seq);
    Ok(())
}

// a client's check of the whole log: every entry must apply, in order
pub fn replay(owner: Key, entries: &[Entry]) -> Result<Names, (usize, Refused)> {
    let mut s = new_names(owner);
    let mut i = 0;
    while i < entries.len() {
        match apply(&mut s, &entries[i]) {
            Ok(()) => {}
            Err(r) => return Err((i, r)),
        }
        i += 1;
    }
    Ok(s)
}

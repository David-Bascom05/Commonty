// Ways in (docs/design/accounts.md, Signing in and Losing things). An
// account in the names log is a key: the key its invite named, or the fleet
// owner's. At sign-up it registers its ways in: its root (the storage owner
// key, which the recovery key holds) and its first way, a device. Later ways
// (devices, security keys, passkeys, a password) are added and removed by
// any way already in. From registration on, the account speaks only through
// its root or a listed way: whatever key its invite named no longer counts,
// and a removed way never comes back, so a revoked device is refused for good.
// Every key speaks for at most one account.

use crate::log::{account_of, contains_key, same_key, Action, Entry, Key, Names};

pub const DEVICE: u8 = 0;
pub const SECURITY_KEY: u8 = 1;
pub const PASSKEY: u8 = 2;
pub const PASSWORD: u8 = 3;

// at most this many ways listed at once, so the log stays small
pub const MAX_WAYS: usize = 32;
// and at most this many removed over the account's life
pub const MAX_REMOVED: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub key: Key,
    pub kind: u8,
}

#[derive(Clone, Debug)]
pub struct Ways {
    // the names log's account key
    pub account: Key,
    // the storage owner key: the recovery key speaks with it
    pub root: Key,
    pub ways: Vec<Way>,
    pub removed: Vec<Key>,
    // the highest sequence number of the account's sign-in steps
    pub last: u64,
}

#[derive(Clone, Debug)]
pub struct SignIn {
    pub accounts: Vec<Ways>,
}

#[derive(Clone, Copy, Debug)]
pub enum Change {
    // the account's root and its first way, once, signed by the account's key
    Register(Key, Way),
    Add(Way),
    Remove(Key),
}

#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub account: Key,
    // the key that signed: the root or a listed way (the account's key for Register)
    pub by: Key,
    pub seq: u64,
    pub change: Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInRefused {
    Replayed,
    NoAccount,
    Registered,
    NotRegistered,
    // the signer does not speak for the account
    NotSpeaker,
    // the key already speaks for an account, or did
    Taken,
    NotListed,
    // a way does not remove itself
    Itself,
    BadKind,
    TooManyWays,
}

pub fn new_sign_in() -> SignIn {
    SignIn {
        accounts: Vec::new(),
    }
}

fn kind_ok(k: u8) -> bool {
    k <= PASSWORD
}

fn way_is(w: &Way, k: &Key) -> bool {
    same_key(&w.key, k)
}

pub fn listed(ways: &[Way], k: &Key) -> bool {
    let mut i = 0;
    while i < ways.len() {
        if way_is(&ways[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// the registration of an account, by its names-log key
pub fn find(s: &SignIn, account: &Key) -> Option<usize> {
    let mut i = 0;
    while i < s.accounts.len() {
        if same_key(&s.accounts[i].account, account) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// the root or a listed way
pub fn speaks(w: &Ways, by: &Key) -> bool {
    same_key(&w.root, by) || listed(&w.ways, by)
}

fn uses(w: &Ways, k: &Key) -> bool {
    same_key(&w.account, k) || speaks(w, k) || contains_key(&w.removed, k)
}

// the key is some registration's account, root, way or removed way
pub fn taken(s: &SignIn, k: &Key) -> bool {
    let mut i = 0;
    while i < s.accounts.len() {
        if uses(&s.accounts[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// whether `by` may sign for the names-log key `signer`: once registered, only
// its root and its ways; before, the key itself
pub fn speaker_ok(s: &SignIn, signer: &Key, by: &Key) -> bool {
    match find(s, signer) {
        Some(i) => speaks(&s.accounts[i], by),
        None => same_key(signer, by),
    }
}

// a key no account is using: anything else invited or claiming would let one
// key speak for two accounts
fn fresh(s: &SignIn, names: &Names, k: &Key) -> bool {
    !taken(s, k) && matches!(account_of(&names.accounts, k), None)
}

// The sign-in rule on a names-log entry, beside log::check: who signed it
// speaks for its signer, and no key in use by an account is invited or claims.
pub fn check_entry(s: &SignIn, names: &Names, e: &Entry, by: &Key) -> Result<(), SignInRefused> {
    if !speaker_ok(s, &e.signer, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    match &e.action {
        Action::Invite(k) => {
            if !fresh(s, names, k) {
                return Err(SignInRefused::Taken);
            }
        }
        Action::RequestInvite(k) => {
            if !fresh(s, names, k) {
                return Err(SignInRefused::Taken);
            }
        }
        Action::Claim(_) => {
            if taken(s, &e.signer) {
                return Err(SignInRefused::Taken);
            }
        }
        _ => {}
    }
    Ok(())
}

fn check_register(
    s: &SignIn,
    names: &Names,
    st: &Step,
    root: &Key,
    w: &Way,
) -> Result<(), SignInRefused> {
    if matches!(account_of(&names.accounts, &st.account), None) {
        return Err(SignInRefused::NoAccount);
    }
    if !matches!(find(s, &st.account), None) {
        return Err(SignInRefused::Registered);
    }
    if !same_key(&st.by, &st.account) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !kind_ok(w.kind) {
        return Err(SignInRefused::BadKind);
    }
    if same_key(root, &w.key) || taken(s, root) || taken(s, &w.key) {
        return Err(SignInRefused::Taken);
    }
    // another account's names-log key never becomes this one's root or way;
    // the account's own key may be its root (the fleet owner's is)
    match account_of(&names.accounts, root) {
        Some(_) => {
            if !same_key(root, &st.account) {
                return Err(SignInRefused::Taken);
            }
        }
        None => {}
    }
    if !matches!(account_of(&names.accounts, &w.key), None) {
        return Err(SignInRefused::Taken);
    }
    Ok(())
}

fn check_add(s: &SignIn, names: &Names, a: usize, w: &Way, by: &Key) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !kind_ok(w.kind) {
        return Err(SignInRefused::BadKind);
    }
    if !fresh(s, names, &w.key) {
        return Err(SignInRefused::Taken);
    }
    if s.accounts[a].ways.len() >= MAX_WAYS {
        return Err(SignInRefused::TooManyWays);
    }
    Ok(())
}

fn check_remove(s: &SignIn, a: usize, k: &Key, by: &Key) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !listed(&s.accounts[a].ways, k) {
        return Err(SignInRefused::NotListed);
    }
    if same_key(k, by) {
        return Err(SignInRefused::Itself);
    }
    if s.accounts[a].removed.len() >= MAX_REMOVED {
        return Err(SignInRefused::TooManyWays);
    }
    Ok(())
}

pub fn check(s: &SignIn, names: &Names, st: &Step) -> Result<(), SignInRefused> {
    match &st.change {
        Change::Register(root, w) => check_register(s, names, st, root, w),
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => {
                if st.seq <= s.accounts[a].last {
                    return Err(SignInRefused::Replayed);
                }
                check_add(s, names, a, w, &st.by)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => {
                if st.seq <= s.accounts[a].last {
                    return Err(SignInRefused::Replayed);
                }
                check_remove(s, a, k, &st.by)
            }
            None => Err(SignInRefused::NotRegistered),
        },
    }
}

fn without(ways: &[Way], k: &Key) -> Vec<Way> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < ways.len() {
        if !way_is(&ways[i], k) {
            out.push(ways[i]);
        }
        i += 1;
    }
    out
}

fn add_way(accounts: &mut Vec<Ways>, a: usize, w: &Way, seq: u64) {
    if a < accounts.len() {
        accounts[a].ways.push(*w);
        accounts[a].last = seq;
    }
}

fn remove_way(accounts: &mut Vec<Ways>, a: usize, k: &Key, seq: u64) {
    if a < accounts.len() {
        let rest = without(&accounts[a].ways, k);
        accounts[a].ways = rest;
        accounts[a].removed.push(*k);
        accounts[a].last = seq;
    }
}

fn effect(s: &mut SignIn, st: &Step) {
    match &st.change {
        Change::Register(root, w) => {
            let mut ways = Vec::new();
            ways.push(*w);
            s.accounts.push(Ways {
                account: st.account,
                root: *root,
                ways,
                removed: Vec::new(),
                last: st.seq,
            });
        }
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => add_way(&mut s.accounts, a, w, st.seq),
            None => {}
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => remove_way(&mut s.accounts, a, k, st.seq),
            None => {}
        },
    }
}

pub fn apply(s: &mut SignIn, names: &Names, st: &Step) -> Result<(), SignInRefused> {
    check(s, names, st)?;
    effect(s, st);
    Ok(())
}

fn counts(w: &Way) -> bool {
    w.kind != PASSWORD
}

fn count_ways(ways: &[Way]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < ways.len() {
        if counts(&ways[i]) {
            n += 1;
        }
        i += 1;
    }
    n
}

// the ways in besides the recovery key and a password (accounts.md: a device,
// a security key or a passkey); below 2 the account is reminded to add one
pub fn ways_in(s: &SignIn, account: &Key) -> usize {
    match find(s, account) {
        Some(a) => count_ways(&s.accounts[a].ways),
        None => 0,
    }
}

pub fn reminder(s: &SignIn, account: &Key) -> bool {
    ways_in(s, account) < 2
}

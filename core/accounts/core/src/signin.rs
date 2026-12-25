// Ways in (docs/design/accounts.md, Signing in and Losing things). An
// account in the names log is a key: the key its invite named, or the fleet
// owner's. At sign-up it registers its ways in: its root (the storage owner
// key, which the recovery key holds) and its first way, a device. Later ways
// (devices, security keys, passkeys, a password) are added and removed by
// any way already in. From registration on, the account speaks only through
// its root or a listed way: whatever key its invite named no longer counts,
// and a removed way never comes back, so a revoked device is refused for good.
// The root itself is replaced only by the root (`Root`, the recovery key
// replaced: docs/design/storage.md), witnessed by a vouched way and
// co-signed by the new root, a key nobody uses; the old root joins the
// removed keys and speaks for nobody again. The account's storage name, the
// first root, stays (`storage`).
//
// Vouched ways (docs/design/accounts.md, Losing things): the first way, and
// any a vouched way added. A way the root alone (or an unvouched way) added
// is not vouched, so a holder of the old recovery key alone vouches for
// nobody. The root or an unvouched way removes a vouched way only after
// asking and waiting `WAIT` of log time, and any step a vouched way signs
// meanwhile (`Contest`, or any other) cancels the asking: an owner with a
// device keeps it, an owner who lost every device waits and then removes the
// lost ones. With no vouched way left, any listed way witnesses the
// hand-over, which vouches for that witness alone and drops the others.
// Every key speaks for at most one account. A key is added only when it
// co-signed the step (`proven`, checked by the caller like every signature),
// so nobody lists someone else's key, and a removal is never refused for
// room: growth is bounded when adding. An account an admin removed from the
// names log speaks no more at all: nothing it signs is taken, no way is added
// or removed, and its ways are dropped (`drop_ways`), never to come back.

use crate::log::{account_of, contains_key, is_guest, is_member, is_removed, same_key, Action, Entry, Key, Names, Request};

pub const DEVICE: u8 = 0;
pub const SECURITY_KEY: u8 = 1;
pub const PASSKEY: u8 = 2;
pub const PASSWORD: u8 = 3;
// a device that signs itself out (the Commonty USB, docs/design/device-backups.md,
// Signing in on a blank machine): never vouched, it only uses, and it goes by
// itself TEMPORARY_LIFE of log time after it was added
pub const TEMPORARY: u8 = 4;
pub const TEMPORARY_LIFE: u64 = 24 * 3600;

// at most this many ways listed at once, so the log stays small
pub const MAX_WAYS: usize = 32;
// at most this many keys added between rotations, on each of an account's
// two counts (by vouched ways; by the root or unvouched ways); removing is
// never refused for it. With MAX_ROTATIONS, an account's removed keys stay
// under 2 * MAX_ADDS * (MAX_ROTATIONS + 1) + MAX_ROTATIONS
pub const MAX_KEYS: usize = 256;
pub const MAX_ADDS: u64 = 256;
// rotations an account makes in its life (each keeps the old root and the
// ways it drops among the removed): as many as the hand-overs a storage chain
// takes (MOST_HAND_OVERS)
pub const MAX_ROTATIONS: u64 = 32;
// how long the root or an unvouched way waits to remove a vouched way: a
// week of log time, for a device of the owner's to contest it (David's to
// tune: longer protects an owner away longer, shorter lets an owner with only
// the recovery key replace it sooner)
pub const WAIT: u64 = 7 * 24 * 3600;
// how often a removal of a vouched way may be asked
pub const ASK_EVERY: u64 = 3600;
// how long a vouched way waits to remove another vouched way (warned on every
// device and by email, "Is this you?"; the recovery key cancels it meanwhile)
pub const DAY: u64 = 24 * 3600;
// how long the root waits when it asks again after a contest; that ask is
// not contested
pub const SECOND: u64 = 14 * 24 * 3600;
// the furthest ahead a rotation may be good until: a day, and a day of clock
// difference
pub const ROTATION_MOST: u64 = 2 * 24 * 3600;

// how many removals one way asked since the last rotation
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskCount {
    pub by: Key,
    pub n: u64,
}

// a removal of a vouched way asked, waiting: who asked, when, how long
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub key: Key,
    pub since: u64,
    // the way or root that asked: only it completes the removal (or the
    // root, which may also cancel it)
    pub by: Key,
    // how long it waits: DAY by a vouched way, WAIT by the root or an
    // unvouched way, SECOND for the root's ask after a contest
    pub wait: u64,
    // a vouched way's step cancels it (the root's or an unvouched way's
    // first ask)
    pub contestable: bool,
    // a vouched way's ask another vouched way disputed: the recovery key
    // alone decides it, and the one that asked removes nothing meanwhile
    pub disputed: bool,
}

// A replacement of the recovery key asked by a vouched device, for a lost
// key (accounts.md, Losing things): after WAIT that device completes it,
// unless any device or the recovery key called it off first
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootAsk {
    pub new: Key,
    pub by: Key,
    pub since: u64,
    // the root in force when it was asked: a rotation since ends the ask
    pub old: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub key: Key,
    pub kind: u8,
}

// a temporary way and the log time it goes at
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Temporary {
    pub key: Key,
    pub until: u64,
}

#[derive(Clone, Debug)]
pub struct Ways {
    // the names log's account key
    pub account: Key,
    // the root in force: the recovery key speaks with it
    pub root: Key,
    // the account's name in storage: the first root, kept when the root moves
    pub storage: Key,
    pub ways: Vec<Way>,
    pub removed: Vec<Key>,
    // the highest sequence number of the account's sign-in steps
    pub last: u64,
    // the ways a vouched way brought in, and those asked to be removed
    pub vouched: Vec<Key>,
    pub pending: Vec<Pending>,
    // keys a vouched way added, and keys the root or an unvouched way added,
    // since the last rotation: each bounded by MAX_ADDS on its own, so the
    // old recovery key's adds never use up the owner's, and a stolen device
    // that used the first up is undone by the next rotation
    pub vouched_adds: u64,
    pub other_adds: u64,
    pub rotations: u64,
    // when a removal was last asked (0: never)
    pub asked_at: u64,
    // the ways a vouched way added, of any kind (and the first): a rotation
    // keeps them, and drops the ways only the root or an unvouched way added
    pub endorsed: Vec<Key>,
    // the ways whose removal by the root was contested: the root's next ask
    // for each is not contested and waits SECOND
    pub contested: Vec<Key>,
    // removals each way has asked since the last rotation: each a log record
    // and its mail, so bounded per asker like the adds (MAX_ADDS); the root
    // is never counted, so one way's asks never stop the recovery key or
    // another way
    pub asks: Vec<AskCount>,
    // a replacement of the recovery key a device asked, waiting (one at a time)
    pub root_ask: Option<RootAsk>,
    // the temporary ways listed, each with when it goes
    pub temporary: Vec<Temporary>,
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
    // the root handed over to a new key, by the root in force, witnessed by
    // a vouched way (any way when none is vouched)
    Root(Key, Key),
    // a vouched way cancels every removal the root or an unvouched way asked first
    Contest,
    // the recovery key cancels a removal asked of this way, whoever asked it
    Cancel(Key),
    // a vouched way (not the one that asked) disputes a vouched way's ask to
    // remove this way: the recovery key decides it
    Dispute(Key),
    // a vouched device asks to replace a lost recovery key with this one,
    // which co-signs; after WAIT the same device completes it
    AskRoot(Key),
    // any device of the account, or the recovery key, calls that ask off
    CancelRoot,
    // the ask completed by the device that made it, for the key it named,
    // which co-signs; the old root goes as at a rotation
    RootByDevice(Key),
}

#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub account: Key,
    // the key that signed: the root or a listed way (the account's key for Register)
    pub by: Key,
    pub seq: u64,
    pub change: Change,
    // every key the step adds, besides the account's own, co-signed it
    pub proven: bool,
    // log time, the Worker's stamp (not signed)
    pub at: u64,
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
    // a key the step adds did not co-sign it
    NotProven,
    // the account was removed from the names log
    Removed,
    // a vouched way's removal asked by the root or an unvouched way: not yet
    Waiting,
    // the account replaced its recovery key MAX_ROTATIONS times
    TooManyRotations,
    // a removal on hold from the member's email: the recovery key decides
    Held,
    // a temporary way only uses
    Temporary,
}

pub fn new_sign_in() -> SignIn {
    SignIn {
        accounts: Vec::new(),
    }
}

fn kind_ok(k: u8) -> bool {
    k <= TEMPORARY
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

// a listed way of kind TEMPORARY
pub fn temporary_way(ways: &[Way], k: &Key) -> bool {
    let mut i = 0;
    while i < ways.len() {
        if way_is(&ways[i], k) && ways[i].kind == TEMPORARY {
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
// its root and its ways; before, the key itself; once removed, nobody
pub fn speaker_ok(s: &SignIn, names: &Names, signer: &Key, by: &Key) -> bool {
    if is_removed(names, signer) {
        return false;
    }
    match find(s, signer) {
        // a way whose removal waits still speaks: no single device silences
        // the others (accounts.md, Losing things)
        Some(i) => speaks(&s.accounts[i], by),
        None => same_key(signer, by),
    }
}

fn request_names(r: &Request, k: &Key) -> bool {
    same_key(&r.key, k)
}

// an open request for the key to be invited
pub fn asked_for(names: &Names, k: &Key) -> bool {
    let mut i = 0;
    while i < names.requests.len() {
        if request_names(&names.requests[i], k) {
            return true;
        }
        i += 1;
    }
    false
}

// the key is in the names log: an account, the owner, invited or asked for
pub fn named(names: &Names, k: &Key) -> bool {
    if same_key(&names.owner, k) {
        return true;
    }
    if contains_key(&names.invited, k) {
        return true;
    }
    if asked_for(names, k) {
        return true;
    }
    has_account(names, k)
}

// (a match inside `||` does not translate for Aeneas)
fn has_account(names: &Names, k: &Key) -> bool {
    !matches!(account_of(&names.accounts, k), None)
}

// a key no account is using: anything else invited or claiming would let one
// key speak for two accounts
fn fresh(s: &SignIn, names: &Names, k: &Key) -> bool {
    !taken(s, k) && matches!(account_of(&names.accounts, k), None)
}

// a key that may become a way in: nobody's, and not waiting in the names log
// to become someone's
fn free_way(s: &SignIn, names: &Names, k: &Key) -> bool {
    !taken(s, k) && !named(names, k)
}

// The sign-in rule on a names-log entry, beside log::check: who signed it
// speaks for its signer, and no key in use by an account is invited or claims.
pub fn check_entry(s: &SignIn, names: &Names, e: &Entry, by: &Key) -> Result<(), SignInRefused> {
    if !speaker_ok(s, names, &e.signer, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    may_in(s, &e.signer, &[], by, entry_power(&e.action))?;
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
        Action::InviteGuest(k) => {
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
    // a member's account, or a guest's: both sign in with ways of their own
    if !is_member(names, &st.account) && !is_guest(names, &st.account) {
        return Err(SignInRefused::NoAccount);
    }
    if !matches!(find(s, &st.account), None) {
        return Err(SignInRefused::Registered);
    }
    if !same_key(&st.by, &st.account) {
        return Err(SignInRefused::NotSpeaker);
    }
    // the first way is vouched, so never temporary
    if !kind_ok(w.kind) || w.kind == TEMPORARY {
        return Err(SignInRefused::BadKind);
    }
    if !st.proven {
        return Err(SignInRefused::NotProven);
    }
    if same_key(root, &w.key) || !free_way(s, names, &w.key) {
        return Err(SignInRefused::Taken);
    }
    // the account's own key may be its root (the fleet owner's is); any
    // other root is a key nobody uses
    if !same_key(root, &st.account) && !free_way(s, names, root) {
        return Err(SignInRefused::Taken);
    }
    Ok(())
}

fn check_add(
    s: &SignIn,
    names: &Names,
    a: usize,
    w: &Way,
    by: &Key,
    proven: bool,
) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    // a way whose removal is asked adds none: it never escapes its removal
    // through a way of its own
    may(&s.accounts[a], &[], by, Power::Grant)?;
    if !kind_ok(w.kind) {
        return Err(SignInRefused::BadKind);
    }
    if !proven {
        return Err(SignInRefused::NotProven);
    }
    if !free_way(s, names, &w.key) {
        return Err(SignInRefused::Taken);
    }
    if s.accounts[a].ways.len() >= MAX_WAYS {
        return Err(SignInRefused::TooManyWays);
    }
    let adds = if contains_key(&s.accounts[a].vouched, by) {
        s.accounts[a].vouched_adds
    } else {
        s.accounts[a].other_adds
    };
    if adds >= MAX_ADDS {
        return Err(SignInRefused::TooManyWays);
    }
    Ok(())
}

fn pending_is(p: &Pending, k: &Key) -> bool {
    same_key(&p.key, k)
}

// when the removal of `k` was asked, if it was
pub fn pending_since(pending: &[Pending], k: &Key) -> Option<u64> {
    let mut i = 0;
    while i < pending.len() {
        if pending_is(&pending[i], k) {
            return Some(pending[i].since);
        }
        i += 1;
    }
    None
}

// how many removals `by` asked since the last rotation
fn asks_of(asks: &[AskCount], by: &Key) -> u64 {
    let mut i = 0;
    while i < asks.len() {
        if same_key(&asks[i].by, by) {
            return asks[i].n;
        }
        i += 1;
    }
    0
}

// the counts with one more ask by `by`
fn counted(asks: &[AskCount], by: &Key) -> Vec<AskCount> {
    let mut out = Vec::new();
    let mut found = false;
    let mut i = 0;
    while i < asks.len() {
        let mut c = asks[i];
        if same_key(&c.by, by) {
            c.n = c.n.saturating_add(1);
            found = true;
        }
        out.push(c);
        i += 1;
    }
    if !found {
        out.push(AskCount { by: *by, n: 1 });
    }
    out
}

// the removal asked of `k`, if any
pub fn pending_of(pending: &[Pending], k: &Key) -> Option<Pending> {
    let mut i = 0;
    while i < pending.len() {
        if pending_is(&pending[i], k) {
            return Some(pending[i]);
        }
        i += 1;
    }
    None
}

fn asked_of(pending: &[Pending], by: &Key) -> bool {
    matches!(pending_of(pending, by), Some(_))
}

// the removal of `by` was asked after `since`: `by` asked first
fn asked_since(pending: &[Pending], by: &Key, since: u64) -> bool {
    match pending_of(pending, by) {
        Some(p) => p.since > since,
        None => false,
    }
}

// some removal of `by` is asked by a way, not the root, and not to be
// contested (the root's own asks go with the rotation)
fn asked_not_contestable(pending: &[Pending], root: &Key, by: &Key) -> bool {
    match pending_of(pending, by) {
        Some(p) => !p.contestable && !same_key(&p.by, root),
        None => false,
    }
}

// a vouched way, or one a vouched way added
fn vouched_or_endorsed(w: &Ways, k: &Key) -> bool {
    contains_key(&w.vouched, k) || contains_key(&w.endorsed, k)
}

// An ask put on hold from the member's email ("Is this you?"): the users
// Worker keeps these, outside the log; the log's own rules see none
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldRef {
    pub key: Key,
    pub by: Key,
    pub since: u64,
}

// What a step asks of the way that signs it (accounts.md, Who may do what)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    // reading, the daily heartbeat, calling off by the root
    Use,
    // a password login
    SignIn,
    Contest,
    Dispute,
    // asking a removal, or completing another's
    Remove,
    // finishing one's own ask, made at that log time
    Finish(u64),
    // adding a way, a password, any names-log step but the heartbeat
    Grant,
    // the outside address, the mail key
    Redirect,
    // witnessing the recovery key's rotation
    Witness,
}

fn held_is(h: &HoldRef, p: &Pending) -> bool {
    same_key(&h.key, &p.key) && same_key(&h.by, &p.by) && h.since == p.since
}

pub fn is_held(holds: &[HoldRef], p: &Pending) -> bool {
    let mut i = 0;
    while i < holds.len() {
        if held_is(&holds[i], p) {
            return true;
        }
        i += 1;
    }
    false
}

// some ask of `by` is held
fn held_target(pending: &[Pending], holds: &[HoldRef], by: &Key) -> bool {
    let mut i = 0;
    while i < pending.len() {
        if same_key(&pending[i].key, by) && is_held(holds, &pending[i]) {
            return true;
        }
        i += 1;
    }
    false
}

// some ask `by` made is held
fn held_asker(pending: &[Pending], holds: &[HoldRef], by: &Key) -> bool {
    let mut i = 0;
    while i < pending.len() {
        if same_key(&pending[i].by, by) && is_held(holds, &pending[i]) {
            return true;
        }
        i += 1;
    }
    false
}

// some ask `by` made was disputed
fn disputed_asker(pending: &[Pending], by: &Key) -> bool {
    let mut i = 0;
    while i < pending.len() {
        if same_key(&pending[i].by, by) && pending[i].disputed {
            return true;
        }
        i += 1;
    }
    false
}

// some ask of the account is held: nothing is granted or redirected on it
fn frozen(pending: &[Pending], holds: &[HoldRef]) -> bool {
    let mut i = 0;
    while i < pending.len() {
        if is_held(holds, &pending[i]) {
            return true;
        }
        i += 1;
    }
    false
}

// The one place that decides what a way may do, by its state (accounts.md,
// Who may do what). The root may do anything. A way whose removal is held
// only contests. Otherwise: one whose removal is asked keeps using, signing
// in only with a device, contesting and disputing, and grants, redirects and
// removes nothing; one whose ask was disputed removes nothing more (the
// recovery key decides); one whose ask is held removes, grants, redirects,
// disputes and witnesses nothing; while any ask of the account is held, no
// way grants or redirects. Contesting stays open to every way.
pub fn may(w: &Ways, holds: &[HoldRef], by: &Key, power: Power) -> Result<(), SignInRefused> {
    if same_key(by, &w.root) {
        return Ok(());
    }
    // a temporary way uses and does nothing else
    if temporary_way(&w.ways, by) {
        return match power {
            Power::Use => Ok(()),
            _ => Err(SignInRefused::Temporary),
        };
    }
    if held_target(&w.pending, holds, by) {
        return match power {
            Power::Contest => Ok(()),
            _ => Err(SignInRefused::Held),
        };
    }
    let asked = asked_of(&w.pending, by);
    let asked_hard = asked_not_contestable(&w.pending, &w.root, by);
    let asker_held = held_asker(&w.pending, holds, by);
    let disputed = disputed_asker(&w.pending, by);
    match power {
        Power::Use => Ok(()),
        Power::Contest => Ok(()),
        Power::SignIn => {
            if asked {
                Err(SignInRefused::Waiting)
            } else {
                Ok(())
            }
        }
        Power::Dispute => {
            if asker_held {
                Err(SignInRefused::Held)
            } else {
                Ok(())
            }
        }
        Power::Remove => {
            if asker_held {
                Err(SignInRefused::Held)
            } else if asked || disputed {
                Err(SignInRefused::Waiting)
            } else {
                Ok(())
            }
        }
        // its own ask, made before its own removal was asked: it finishes it
        // (a way asked of later, a target's answer, stops nothing it began)
        Power::Finish(since) => {
            if asker_held {
                Err(SignInRefused::Held)
            } else if disputed || (asked && !asked_since(&w.pending, by, since)) {
                Err(SignInRefused::Waiting)
            } else {
                Ok(())
            }
        }
        // the root's rotation clears what it or an unvouched way asked: only
        // a device asked of by another device waits
        Power::Witness => {
            if asker_held {
                Err(SignInRefused::Held)
            } else if asked_hard {
                Err(SignInRefused::Waiting)
            } else {
                Ok(())
            }
        }
        Power::Grant | Power::Redirect => {
            if asker_held || frozen(&w.pending, holds) {
                Err(SignInRefused::Held)
            } else if asked {
                Err(SignInRefused::Waiting)
            } else {
                Ok(())
            }
        }
    }
}

// `may` for a way of `account`; an account not registered yet has no states
pub fn may_in(s: &SignIn, account: &Key, holds: &[HoldRef], by: &Key, power: Power) -> Result<(), SignInRefused> {
    match find(s, account) {
        Some(a) => may(&s.accounts[a], holds, by, power),
        None => Ok(()),
    }
}

// a temporary way removing itself: done at once, since it takes nothing from
// anyone else
pub fn leaves(w: &Ways, k: &Key, by: &Key) -> bool {
    same_key(k, by) && temporary_way(&w.ways, k)
}

// the power removing `k` asks of `by`: finishing its own ask, or removing
pub fn remove_power(w: &Ways, k: &Key, by: &Key) -> Power {
    match pending_of(&w.pending, k) {
        Some(p) => {
            if same_key(&p.by, by) {
                Power::Finish(p.since)
            } else {
                Power::Remove
            }
        }
        None => Power::Remove,
    }
}

// the power a step asks of its signer, as the account stands
pub fn step_power(s: &SignIn, st: &Step) -> Power {
    match st.change {
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => {
                if leaves(&s.accounts[a], &k, &st.by) {
                    Power::Use
                } else {
                    remove_power(&s.accounts[a], &k, &st.by)
                }
            }
            None => Power::Remove,
        },
        _ => change_power(&st.change),
    }
}

// the power a sign-in step asks of its signer
pub fn change_power(c: &Change) -> Power {
    match c {
        Change::Register(_, _) => Power::Grant,
        Change::Add(_) => Power::Grant,
        Change::Remove(_) => Power::Remove,
        Change::Root(_, _) => Power::Grant,
        Change::Contest => Power::Contest,
        Change::Cancel(_) => Power::Use,
        Change::Dispute(_) => Power::Dispute,
        Change::AskRoot(_) => Power::Grant,
        Change::CancelRoot => Power::Contest,
        Change::RootByDevice(_) => Power::Witness,
    }
}

// the power a names-log step asks of its signer
pub fn entry_power(a: &Action) -> Power {
    match a {
        Action::Heartbeat => Power::Use,
        _ => Power::Grant,
    }
}

// whether a removal is only asked now: of a vouched way, not asked before
// (by anyone: a vouched way's removal always waits)
fn only_asks(w: &Ways, k: &Key) -> bool {
    contains_key(&w.vouched, k) && matches!(pending_of(&w.pending, k), None)
}

// A new root: only the root in force hands over, co-signed by the new one,
// which must be a key nobody uses or waits for; the old one is kept among the
// removed, bounded like an added way
// a listed way of kind DEVICE
fn device_way(ways: &[Way], k: &Key) -> bool {
    let mut i = 0;
    while i < ways.len() {
        if way_is(&ways[i], k) && ways[i].kind == DEVICE {
            return true;
        }
        i += 1;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn check_root(
    s: &SignIn,
    names: &Names,
    a: usize,
    k: &Key,
    witness: &Key,
    by: &Key,
    proven: bool,
    at: u64,
    until: u64,
    legacy: bool,
) -> Result<(), SignInRefused> {
    if !same_key(&s.accounts[a].root, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !proven {
        return Err(SignInRefused::NotProven);
    }
    // its number is the log time it is good until: a step the owner gave up
    // on never lands later
    if at > until {
        return Err(SignInRefused::Replayed);
    }
    // and not far ahead, for records after the cut-over (one before it
    // replays as it was taken)
    if !legacy && until - at > ROTATION_MOST {
        return Err(SignInRefused::Replayed);
    }
    // a vouched device witnesses it, or any listed device when none is vouched
    if !device_way(&s.accounts[a].ways, witness) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !s.accounts[a].vouched.is_empty() && !contains_key(&s.accounts[a].vouched, witness) {
        return Err(SignInRefused::NotSpeaker);
    }
    // not by a device another device asked to remove, or whose own ask was
    // disputed (the recovery key calls the ask off first, if it is the owner's)
    may(&s.accounts[a], &[], witness, Power::Witness)?;
    if !free_way(s, names, k) {
        return Err(SignInRefused::Taken);
    }
    // no cap on ways ever refuses a rotation; only the lifetime count does
    if s.accounts[a].rotations >= MAX_ROTATIONS {
        return Err(SignInRefused::TooManyRotations);
    }
    Ok(())
}

// An ask still standing: the root it was asked of is in force, and the
// device that asked is still one of the account's
fn ask_live(w: &Ways) -> bool {
    match w.root_ask {
        Some(r) => same_key(&r.old, &w.root) && device_way(&w.ways, &r.by),
        None => false,
    }
}

// A vouched device asks to replace the recovery key: one ask at a time, the
// new key co-signs and is one nobody uses or waits for, and the device may
// grant (no removal of it asked or held)
fn check_ask_root(s: &SignIn, names: &Names, a: usize, k: &Key, by: &Key, proven: bool) -> Result<(), SignInRefused> {
    let w = &s.accounts[a];
    if !device_way(&w.ways, by) || !contains_key(&w.vouched, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    may(w, &[], by, Power::Grant)?;
    if !proven {
        return Err(SignInRefused::NotProven);
    }
    if ask_live(w) {
        return Err(SignInRefused::Waiting);
    }
    if !free_way(s, names, k) {
        return Err(SignInRefused::Taken);
    }
    if w.rotations >= MAX_ROTATIONS {
        return Err(SignInRefused::TooManyRotations);
    }
    Ok(())
}

// any listed device, or the recovery key, calls off an ask waiting
fn check_cancel_root(s: &SignIn, a: usize, by: &Key) -> Result<(), SignInRefused> {
    let w = &s.accounts[a];
    if !same_key(&w.root, by) && !device_way(&w.ways, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if w.root_ask.is_none() {
        return Err(SignInRefused::NotListed);
    }
    Ok(())
}

// The ask completed: by the device that asked, still vouched and not asked
// to be removed, for the key it named, once WAIT has passed since, with the
// root it was asked of still in force; the new key co-signs; its number is
// the log time it is good until, as a rotation's
#[allow(clippy::too_many_arguments)]
fn check_root_by_device(
    s: &SignIn,
    names: &Names,
    a: usize,
    k: &Key,
    by: &Key,
    proven: bool,
    at: u64,
    until: u64,
) -> Result<(), SignInRefused> {
    let w = &s.accounts[a];
    let r = match w.root_ask {
        Some(r) => r,
        None => return Err(SignInRefused::NotListed),
    };
    if !same_key(&r.by, by) || !same_key(&r.new, k) || !same_key(&r.old, &w.root) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !device_way(&w.ways, by) || !contains_key(&w.vouched, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if at < r.since.saturating_add(WAIT) {
        return Err(SignInRefused::Waiting);
    }
    if !proven {
        return Err(SignInRefused::NotProven);
    }
    if at > until || until - at > ROTATION_MOST {
        return Err(SignInRefused::Replayed);
    }
    may(w, &[], by, Power::Witness)?;
    if !free_way(s, names, k) {
        return Err(SignInRefused::Taken);
    }
    if w.rotations >= MAX_ROTATIONS {
        return Err(SignInRefused::TooManyRotations);
    }
    Ok(())
}

fn check_remove(s: &SignIn, a: usize, k: &Key, by: &Key, at: u64) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !listed(&s.accounts[a].ways, k) {
        return Err(SignInRefused::NotListed);
    }
    if same_key(k, by) {
        if temporary_way(&s.accounts[a].ways, k) {
            return Ok(());
        }
        return Err(SignInRefused::Itself);
    }
    let w = &s.accounts[a];
    // a stolen device being revoked takes no other device with it
    may(w, &[], by, remove_power(w, k, by))?;
    if !contains_key(&w.vouched, k) {
        return Ok(());
    }
    // a vouched way: asked, then removed once its wait is over
    match pending_of(&w.pending, k) {
        Some(p) => completes(w, &p, by, at),
        None => may_ask(w, k, by, at),
    }
}

// An asked removal completes: at once by the root when a vouched way asked
// (the recovery key decides); after the wait by the one that asked, unless
// another device disputed it. An unvouched way's ask the root never hurries:
// the root would add a way, have it ask, and skip the week
fn completes(w: &Ways, p: &Pending, by: &Key, at: u64) -> Result<(), SignInRefused> {
    if same_key(by, &w.root) && !p.contestable && !same_key(&p.by, &w.root) {
        return Ok(());
    }
    // disputed: the recovery key alone decides
    if p.disputed {
        return Err(SignInRefused::Waiting);
    }
    if at < p.since.saturating_add(p.wait) {
        return Err(SignInRefused::Waiting);
    }
    if same_key(by, &p.by) {
        return Ok(());
    }
    Err(SignInRefused::Waiting)
}

// the root or an unvouched way asks at most once an ASK_EVERY: the log does
// not grow at every sync between an old key's asks and the owner's contests
fn may_ask(w: &Ways, k: &Key, by: &Key, at: u64) -> Result<(), SignInRefused> {
    // a way that asked MAX_ADDS removals since the last rotation asks no more;
    // the root is never counted
    if !same_key(by, &w.root) && asks_of(&w.asks, by) >= MAX_ADDS {
        return Err(SignInRefused::TooManyWays);
    }
    if vouched_or_endorsed(w, by) {
        return Ok(());
    }
    // after a contest only the recovery key asks again for that way: an
    // unvouched way does not ask forever
    if !same_key(by, &w.root) && contains_key(&w.contested, k) {
        return Err(SignInRefused::Waiting);
    }
    if w.asked_at == 0 {
        return Ok(());
    }
    if at < w.asked_at.saturating_add(ASK_EVERY) {
        return Err(SignInRefused::Waiting);
    }
    Ok(())
}

// A vouched way, not the one that asked, disputes a vouched way's ask not
// disputed yet
fn check_dispute(s: &SignIn, a: usize, k: &Key, by: &Key) -> Result<(), SignInRefused> {
    let w = &s.accounts[a];
    if !contains_key(&w.vouched, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    may(w, &[], by, Power::Dispute)?;
    match pending_of(&w.pending, k) {
        Some(p) => {
            // not by the one that asked, nor the one asked of: a stolen device
            // freezes no owner's device by disputing its own removal
            if p.contestable || p.disputed || same_key(&p.by, &w.root) || same_key(&p.by, by) || same_key(&p.key, by) {
                return Err(SignInRefused::NotListed);
            }
            Ok(())
        }
        None => Err(SignInRefused::NotListed),
    }
}

// The recovery key cancels a removal asked, whoever asked it
fn check_cancel(s: &SignIn, a: usize, k: &Key, by: &Key) -> Result<(), SignInRefused> {
    if !same_key(&s.accounts[a].root, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if matches!(pending_of(&s.accounts[a].pending, k), None) {
        return Err(SignInRefused::NotListed);
    }
    Ok(())
}

// the first rule: speaks, listed, not itself
fn check_remove_first(s: &SignIn, a: usize, k: &Key, by: &Key) -> Result<(), SignInRefused> {
    if !speaks(&s.accounts[a], by) {
        return Err(SignInRefused::NotSpeaker);
    }
    if !listed(&s.accounts[a].ways, k) {
        return Err(SignInRefused::NotListed);
    }
    if same_key(k, by) {
        return Err(SignInRefused::Itself);
    }
    Ok(())
}

fn check_contest(s: &SignIn, a: usize, by: &Key) -> Result<(), SignInRefused> {
    if !contains_key(&s.accounts[a].vouched, by) {
        return Err(SignInRefused::NotSpeaker);
    }
    // only something contestable is contested: the log grows by no empty steps
    if !any_contestable(&s.accounts[a].pending) {
        return Err(SignInRefused::NotListed);
    }
    Ok(())
}

// each step the one after the last: no gaps, so no number skips ahead and
// freezes the account
fn next_seq(last: u64, seq: u64) -> bool {
    if last == u64::MAX {
        return false;
    }
    seq == last + 1
}

// The log's sign-in records before this index were taken under the first
// rules (numbers only rising, a removal done at once); every later one meets
// today's, on replay too. Anything today's rules take, the first take too.
pub const SIGNIN_CUTOVER: u64 = 3;

// the first rules' order: a number above the last
fn seq_ok(last: u64, seq: u64, legacy: bool) -> bool {
    if legacy {
        return seq > last;
    }
    next_seq(last, seq)
}

pub fn check(s: &SignIn, names: &Names, st: &Step) -> Result<(), SignInRefused> {
    check_rules(s, names, st, false)
}

pub fn check_rules(s: &SignIn, names: &Names, st: &Step, legacy: bool) -> Result<(), SignInRefused> {
    if is_removed(names, &st.account) {
        return Err(SignInRefused::Removed);
    }
    match &st.change {
        Change::Register(root, w) => check_register(s, names, st, root, w),
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_add(s, names, a, w, &st.by, st.proven)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                if legacy {
                    return check_remove_first(s, a, k, &st.by);
                }
                check_remove(s, a, k, &st.by, st.at)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        // no sequence number: the root in force signs it, and the old one is
        // removed by it, so it never applies twice, and no other step stales it
        Change::Root(k, w) => match find(s, &st.account) {
            Some(a) => {
                check_root(s, names, a, k, w, &st.by, st.proven, st.at, st.seq, legacy)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Contest => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_contest(s, a, &st.by)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Cancel(k) => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_cancel(s, a, k, &st.by)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::Dispute(k) => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_dispute(s, a, k, &st.by)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::AskRoot(k) => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_ask_root(s, names, a, k, &st.by, st.proven)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        Change::CancelRoot => match find(s, &st.account) {
            Some(a) => {
                if !seq_ok(s.accounts[a].last, st.seq, legacy) {
                    return Err(SignInRefused::Replayed);
                }
                check_cancel_root(s, a, &st.by)
            }
            None => Err(SignInRefused::NotRegistered),
        },
        // no sequence number, as Root: its number is the time it is good until
        Change::RootByDevice(k) => match find(s, &st.account) {
            Some(a) => check_root_by_device(s, names, a, k, &st.by, st.proven, st.at, st.seq),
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

fn add_way(accounts: &mut Vec<Ways>, a: usize, w: &Way, by: &Key, seq: u64) {
    if a < accounts.len() {
        if contains_key(&accounts[a].vouched, by) {
            accounts[a].vouched_adds = accounts[a].vouched_adds.saturating_add(1);
        } else {
            accounts[a].other_adds = accounts[a].other_adds.saturating_add(1);
        }
        accounts[a].ways.push(*w);
        accounts[a].last = seq;
    }
}

fn move_root(accounts: &mut Vec<Ways>, a: usize, k: &Key, witness: &Key) {
    if a < accounts.len() {
        let old = accounts[a].root;
        accounts[a].removed.push(old);
        accounts[a].root = *k;
        // whatever the old root asked is dropped with it, and its adds count no more
        accounts[a].pending = Vec::new();
        accounts[a].contested = Vec::new();
        accounts[a].asked_at = 0;
        accounts[a].asks = Vec::new();
        accounts[a].other_adds = 0;
        accounts[a].vouched_adds = 0;
        accounts[a].rotations = accounts[a].rotations.saturating_add(1);
        if accounts[a].vouched.is_empty() {
            // a hand-over with none vouched vouches for its witness alone
            let mut v = Vec::new();
            v.push(*witness);
            accounts[a].vouched = v;
        }
        // ways only a root key (the old one) or an unvouched way added go
        drop_unvouched(accounts, a);
    }
}

fn drop_unvouched(accounts: &mut Vec<Ways>, a: usize) {
    if a < accounts.len() {
        let mut kept = Vec::new();
        let mut gone = Vec::new();
        let mut i = 0;
        while i < accounts[a].ways.len() {
            let w = accounts[a].ways[i];
            if contains_key(&accounts[a].vouched, &w.key) || contains_key(&accounts[a].endorsed, &w.key) {
                kept.push(w);
            } else {
                gone.push(w.key);
            }
            i += 1;
        }
        accounts[a].ways = kept;
        let mut j = 0;
        while j < gone.len() {
            accounts[a].removed.push(gone[j]);
            j += 1;
        }
    }
}

// a way a vouched way added is vouched
// a device way a vouched way added is vouched; a password, passkey or
// security key never is (whoever learns a password could witness with it)
fn vouch(accounts: &mut Vec<Ways>, a: usize, w: &Way, by: &Key) {
    if a < accounts.len() && contains_key(&accounts[a].vouched, by) && w.kind != TEMPORARY {
        // any way a vouched way added stays at a rotation
        accounts[a].endorsed.push(w.key);
        if w.kind == DEVICE {
            accounts[a].vouched.push(w.key);
        }
    }
}

fn any_contestable(pending: &[Pending]) -> bool {
    let mut i = 0;
    while i < pending.len() {
        if pending[i].contestable {
            return true;
        }
        i += 1;
    }
    false
}

// a step a vouched way signed cancels every removal the root or an
// unvouched way asked first (a device whose removal the old key asked
// contests it); the root's next ask of each is not contested. A vouched or
// endorsed way's ask is not cancelled this way: only the recovery key cancels it
fn contest(accounts: &mut Vec<Ways>, a: usize, by: &Key, seq: u64) {
    if a < accounts.len() && contains_key(&accounts[a].vouched, by) {
        let mut kept = Vec::new();
        let mut i = 0;
        while i < accounts[a].pending.len() {
            let p = accounts[a].pending[i];
            if p.contestable {
                if !contains_key(&accounts[a].contested, &p.key) {
                    accounts[a].contested.push(p.key);
                }
            } else {
                kept.push(p);
            }
            i += 1;
        }
        accounts[a].pending = kept;
        accounts[a].last = seq;
    }
}

fn ask_removal(accounts: &mut Vec<Ways>, a: usize, k: &Key, by: &Key, at: u64, seq: u64) {
    if a < accounts.len() {
        if !same_key(by, &accounts[a].root) {
            let counts = counted(&accounts[a].asks, by);
            accounts[a].asks = counts;
        }
        // a vouched way, or one a vouched way added (a passkey, a password),
        // asks as the owner does: a day, and only the recovery key cancels it
        let by_vouched = vouched_or_endorsed(&accounts[a], by);
        // the root's ask again after a contest: two weeks, not contested
        let again = same_key(by, &accounts[a].root) && contains_key(&accounts[a].contested, k);
        let wait = if by_vouched {
            DAY
        } else if again {
            SECOND
        } else {
            WAIT
        };
        if !by_vouched {
            accounts[a].asked_at = at;
        }
        accounts[a].pending.push(Pending {
            key: *k,
            since: at,
            by: *by,
            wait,
            contestable: !by_vouched && !again,
            disputed: false,
        });
        accounts[a].last = seq;
    }
}

fn dispute(accounts: &mut Vec<Ways>, a: usize, k: &Key, seq: u64) {
    if a < accounts.len() {
        let mut out = Vec::new();
        let mut i = 0;
        while i < accounts[a].pending.len() {
            let mut p = accounts[a].pending[i];
            if same_key(&p.key, k) {
                p.disputed = true;
            }
            out.push(p);
            i += 1;
        }
        accounts[a].pending = out;
        accounts[a].last = seq;
    }
}

fn cancel(accounts: &mut Vec<Ways>, a: usize, k: &Key, seq: u64) {
    if a < accounts.len() {
        let p = pending_without(&accounts[a].pending, k);
        accounts[a].pending = p;
        accounts[a].last = seq;
    }
}

fn keys_without(keys: &[Key], k: &Key) -> Vec<Key> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < keys.len() {
        if !same_key(&keys[i], k) {
            out.push(keys[i]);
        }
        i += 1;
    }
    out
}

fn pending_without(pending: &[Pending], k: &Key) -> Vec<Pending> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pending.len() {
        if !pending_is(&pending[i], k) {
            out.push(pending[i]);
        }
        i += 1;
    }
    out
}

// the asks of `k` and the asks `k` made gone
// Keep the nested branches used by the extracted pending_free_of_loop_spec.
#[allow(clippy::collapsible_if)]
fn pending_free_of(pending: &[Pending], k: &Key) -> Vec<Pending> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pending.len() {
        let p = pending[i];
        if !pending_is(&p, k) {
            if !same_key(&p.by, k) {
                out.push(p);
            }
        }
        i += 1;
    }
    out
}

// a removed way is no longer vouched nor asked about, and what it asked
// goes with it (nothing waits on a way that is gone)
fn unvouch(accounts: &mut Vec<Ways>, a: usize, k: &Key) {
    if a < accounts.len() {
        let v = keys_without(&accounts[a].vouched, k);
        accounts[a].vouched = v;
        let e = keys_without(&accounts[a].endorsed, k);
        accounts[a].endorsed = e;
        let p = pending_free_of(&accounts[a].pending, k);
        accounts[a].pending = p;
    }
}

fn ask_root(accounts: &mut Vec<Ways>, a: usize, k: &Key, by: &Key, at: u64, seq: u64) {
    if a < accounts.len() {
        let old = accounts[a].root;
        accounts[a].root_ask = Some(RootAsk { new: *k, by: *by, since: at, old });
        accounts[a].last = seq;
    }
}

fn cancel_root_only(accounts: &mut Vec<Ways>, a: usize) {
    if a < accounts.len() {
        accounts[a].root_ask = None;
    }
}

fn cancel_root(accounts: &mut Vec<Ways>, a: usize, seq: u64) {
    if a < accounts.len() {
        accounts[a].root_ask = None;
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

fn effect(s: &mut SignIn, st: &Step, legacy: bool) {
    match &st.change {
        Change::Register(root, w) => {
            let mut ways = Vec::new();
            ways.push(*w);
            let mut vouched = Vec::new();
            if w.kind == DEVICE {
                vouched.push(w.key);
            }
            let mut endorsed = Vec::new();
            endorsed.push(w.key);
            s.accounts.push(Ways {
                account: st.account,
                root: *root,
                storage: *root,
                ways,
                removed: Vec::new(),
                last: st.seq,
                vouched,
                pending: Vec::new(),
                vouched_adds: 1,
                other_adds: 0,
                rotations: 0,
                asked_at: 0,
                endorsed,
                contested: Vec::new(),
                asks: Vec::new(),
                root_ask: None,
                temporary: Vec::new(),
            });
        }
        Change::Add(w) => match find(s, &st.account) {
            Some(a) => {
                add_way(&mut s.accounts, a, w, &st.by, st.seq);
                vouch(&mut s.accounts, a, w, &st.by);
                contest(&mut s.accounts, a, &st.by, st.seq);
                if w.kind == TEMPORARY {
                    add_temporary(&mut s.accounts, a, &w.key, st.at);
                }
            }
            None => {}
        },
        Change::Remove(k) => match find(s, &st.account) {
            Some(a) => {
                if !legacy && only_asks(&s.accounts[a], k) {
                    ask_removal(&mut s.accounts, a, k, &st.by, st.at, st.seq);
                } else {
                    remove_way(&mut s.accounts, a, k, st.seq);
                    unvouch(&mut s.accounts, a, k);
                    contest(&mut s.accounts, a, &st.by, st.seq);
                    forget_temporary(&mut s.accounts, a, k);
                }
            }
            None => {}
        },
        Change::Root(k, w) => match find(s, &st.account) {
            Some(a) => move_root(&mut s.accounts, a, k, w),
            None => {}
        },
        Change::Contest => match find(s, &st.account) {
            Some(a) => contest(&mut s.accounts, a, &st.by, st.seq),
            None => {}
        },
        Change::Cancel(k) => match find(s, &st.account) {
            Some(a) => cancel(&mut s.accounts, a, k, st.seq),
            None => {}
        },
        Change::Dispute(k) => match find(s, &st.account) {
            Some(a) => dispute(&mut s.accounts, a, k, st.seq),
            None => {}
        },
        Change::AskRoot(k) => match find(s, &st.account) {
            Some(a) => ask_root(&mut s.accounts, a, k, &st.by, st.at, st.seq),
            None => {}
        },
        Change::CancelRoot => match find(s, &st.account) {
            Some(a) => cancel_root(&mut s.accounts, a, st.seq),
            None => {}
        },
        Change::RootByDevice(k) => match find(s, &st.account) {
            Some(a) => {
                move_root(&mut s.accounts, a, k, &st.by);
                cancel_root_only(&mut s.accounts, a);
            }
            None => {}
        },
    }
}

fn add_temporary(accounts: &mut Vec<Ways>, a: usize, k: &Key, at: u64) {
    if a < accounts.len() {
        accounts[a].temporary.push(Temporary {
            key: *k,
            until: at.saturating_add(TEMPORARY_LIFE),
        });
    }
}

fn temporary_is(t: &Temporary, k: &Key) -> bool {
    same_key(&t.key, k)
}

fn temporary_without(t: &[Temporary], k: &Key) -> Vec<Temporary> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if !temporary_is(&t[i], k) {
            out.push(t[i]);
        }
        i += 1;
    }
    out
}

fn forget_temporary(accounts: &mut Vec<Ways>, a: usize, k: &Key) {
    if a < accounts.len() {
        let t = temporary_without(&accounts[a].temporary, k);
        accounts[a].temporary = t;
    }
}

// the temporary ways of registration `a` whose time is up at `at`
fn expired(t: &[Temporary], at: u64) -> Vec<Key> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if t[i].until <= at {
            out.push(t[i].key);
        }
        i += 1;
    }
    out
}

fn expire_account(accounts: &mut Vec<Ways>, a: usize, at: u64) {
    if a < accounts.len() {
        let gone = expired(&accounts[a].temporary, at);
        let mut j = 0;
        while j < gone.len() {
            let k = gone[j];
            if listed(&accounts[a].ways, &k) {
                let rest = without(&accounts[a].ways, &k);
                accounts[a].ways = rest;
                accounts[a].removed.push(k);
                let p = pending_free_of(&accounts[a].pending, &k);
                accounts[a].pending = p;
            }
            let t = temporary_without(&accounts[a].temporary, &k);
            accounts[a].temporary = t;
            j += 1;
        }
    }
}

// Before anything at log time `at` (a record, or a request the users Worker
// answers): every temporary way whose time is up goes, kept as removed like
// any removed way, so it never speaks again. Replaying a log does the same at
// each record's time, so every reader drops it at the same place
pub fn expire(s: &mut SignIn, at: u64) {
    let mut a = 0;
    while a < s.accounts.len() {
        expire_account(&mut s.accounts, a, at);
        a += 1;
    }
}

// every way of a removed account dropped: each stays taken (in `removed`),
// so it never speaks for anyone again
fn drop_all(accounts: &mut Vec<Ways>, a: usize) {
    if a < accounts.len() {
        let mut i = 0;
        while i < accounts[a].ways.len() {
            let k = accounts[a].ways[i].key;
            accounts[a].removed.push(k);
            i += 1;
        }
        accounts[a].ways = Vec::new();
    }
}

// After the names log removed `account`: its ways go
pub fn drop_ways(s: &mut SignIn, account: &Key) {
    match find(s, account) {
        Some(a) => drop_all(&mut s.accounts, a),
        None => {}
    }
}

pub fn apply(s: &mut SignIn, names: &Names, st: &Step) -> Result<(), SignInRefused> {
    apply_rules(s, names, st, false)
}

// the record at `index` of the log: the first rules before SIGNIN_CUTOVER
pub fn apply_at(s: &mut SignIn, names: &Names, st: &Step, index: u64) -> Result<(), SignInRefused> {
    apply_rules(s, names, st, index < SIGNIN_CUTOVER)
}

fn apply_rules(s: &mut SignIn, names: &Names, st: &Step, legacy: bool) -> Result<(), SignInRefused> {
    check_rules(s, names, st, legacy)?;
    effect(s, st, legacy);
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

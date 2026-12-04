// Name holds at sign-up (docs/design/accounts.md, Signing in): the person
// picks a username first and it is held for them while they set up their
// ways in. A hold belongs to one invite, which holds one name at a time
// (picking another drops the old hold), lasts HOLD_SECS from when it was
// placed and is never extended. Holds live in the Worker only: a held name
// is never written into the log until the claim completes.

use crate::log::{account_of, contains_key, holder, same_key, Key, Names};
use crate::username::{same, valid, Name};

pub const HOLD_SECS: u64 = 30 * 60;

#[derive(Clone, Debug)]
pub struct Hold {
    pub invite: Key,
    pub name: Name,
    // the hold ends here: placed + HOLD_SECS
    pub until: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldRefused {
    BadName,
    NotInvited,
    HasAccount,
    // an account holds it, now or as an earlier name
    NameHeld,
    // another invite's hold is on it
    HeldByOther,
    // the clock is at its end
    Clock,
}

pub fn live(h: &Hold, now: u64) -> bool {
    now < h.until
}

fn by(h: &Hold, invite: &Key) -> bool {
    same_key(&h.invite, invite)
}

fn on(h: &Hold, n: &[u8]) -> bool {
    same(h.name.bytes(), n)
}

fn other_live_on(h: &Hold, n: &[u8], invite: &Key, now: u64) -> bool {
    live(h, now) && on(h, n) && !by(h, invite)
}

// a live hold on `n` by an invite other than `invite`
pub fn held_by_other(holds: &[Hold], n: &[u8], invite: &Key, now: u64) -> bool {
    let mut i = 0;
    while i < holds.len() {
        if other_live_on(&holds[i], n, invite, now) {
            return true;
        }
        i += 1;
    }
    false
}

// the invite's live hold, if it has one
pub fn hold_of(holds: &[Hold], invite: &Key, now: u64) -> Option<usize> {
    let mut i = 0;
    while i < holds.len() {
        if by(&holds[i], invite) && live(&holds[i], now) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn may_hold(s: &Names, invite: &Key) -> bool {
    same_key(&s.owner, invite) || contains_key(&s.invited, invite)
}

// who may hold a name: the fleet's owner or an invited key, with no account yet
pub fn check_hold(
    s: &Names,
    holds: &[Hold],
    invite: &Key,
    n: &Name,
    now: u64,
) -> Result<(), HoldRefused> {
    if !valid(n.bytes()) {
        return Err(HoldRefused::BadName);
    }
    if !may_hold(s, invite) {
        return Err(HoldRefused::NotInvited);
    }
    if !matches!(account_of(&s.accounts, invite), None) {
        return Err(HoldRefused::HasAccount);
    }
    if !matches!(holder(&s.accounts, n.bytes()), None) {
        return Err(HoldRefused::NameHeld);
    }
    if held_by_other(holds, n.bytes(), invite, now) {
        return Err(HoldRefused::HeldByOther);
    }
    Ok(())
}

fn kept(h: &Hold, invite: &Key, now: u64) -> bool {
    live(h, now) && !by(h, invite)
}

// the live holds of other invites, in order
pub fn release(holds: &[Hold], invite: &Key, now: u64) -> Vec<Hold> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < holds.len() {
        if kept(&holds[i], invite, now) {
            out.push(holds[i].clone());
        }
        i += 1;
    }
    out
}

// The holds after `invite` holds `n` at `now`: expired holds and the invite's
// hold on another name go; its live hold on this name stays as it was (never
// extended); otherwise a new one lasts HOLD_SECS. Checked first by check_hold.
pub fn place(
    s: &Names,
    holds: &[Hold],
    invite: &Key,
    n: &Name,
    now: u64,
) -> Result<Vec<Hold>, HoldRefused> {
    check_hold(s, holds, invite, n, now)?;
    let mut out = release(holds, invite, now);
    match hold_of(holds, invite, now) {
        Some(i) => {
            if on(&holds[i], n.bytes()) {
                out.push(holds[i].clone());
                return Ok(out);
            }
        }
        None => {}
    }
    match now.checked_add(HOLD_SECS) {
        Some(until) => {
            out.push(Hold {
                invite: *invite,
                name: n.clone(),
                until,
            });
            Ok(out)
        }
        None => Err(HoldRefused::Clock),
    }
}

// a claim of `n` through `invite` (or the owner's key) at `now`: no other
// invite's live hold is on the name
pub fn may_claim(holds: &[Hold], invite: &Key, n: &[u8], now: u64) -> bool {
    !held_by_other(holds, n, invite, now)
}

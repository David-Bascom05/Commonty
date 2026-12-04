// Password guesses (docs/design/accounts.md, Signing in): every OPAQUE
// login goes through the Worker, which counts each attempt as a guess when
// it starts (the answer alone lets a client test a password, so a guess is
// spent whether or not it finishes). FREE_GUESSES in a row, then the
// account's password is locked: LOCK_SECS, doubling with each guess after,
// up to MAX_LOCK_SECS. A login that finishes starts the count again.

use crate::log::{same_key, Key};

pub const FREE_GUESSES: u64 = 5;
pub const LOCK_SECS: u64 = 60 * 60;
pub const MAX_LOCK_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guesses {
    pub account: Key,
    // guesses since the last login that finished
    pub spent: u64,
    // no guess before this time
    pub locked_until: u64,
}

pub fn fresh(account: &Key) -> Guesses {
    Guesses {
        account: *account,
        spent: 0,
        locked_until: 0,
    }
}

pub fn may_guess(g: &Guesses, now: u64) -> bool {
    now >= g.locked_until
}

// LOCK_SECS doubled once per guess past the free ones, at most MAX_LOCK_SECS
pub fn lock_for(spent: u64) -> u64 {
    if spent < FREE_GUESSES {
        return 0;
    }
    let mut t = LOCK_SECS;
    let mut i = FREE_GUESSES;
    while i < spent && t < MAX_LOCK_SECS {
        t *= 2;
        i += 1;
    }
    if t > MAX_LOCK_SECS {
        MAX_LOCK_SECS
    } else {
        t
    }
}

// one guess at `now`, which may_guess allowed
pub fn guessed(g: &Guesses, now: u64) -> Guesses {
    let spent = g.spent.saturating_add(1);
    let wait = lock_for(spent);
    let locked_until = if wait == 0 {
        g.locked_until
    } else {
        now.saturating_add(wait)
    };
    Guesses {
        account: g.account,
        spent,
        locked_until,
    }
}

pub fn finished(g: &Guesses) -> Guesses {
    fresh(&g.account)
}

pub fn find(all: &[Guesses], account: &Key) -> Option<usize> {
    let mut i = 0;
    while i < all.len() {
        if same_key(&all[i].account, account) {
            return Some(i);
        }
        i += 1;
    }
    None
}

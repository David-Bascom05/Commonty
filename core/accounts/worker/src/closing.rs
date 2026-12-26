// Closing an account (docs/design/accounts.md, Closing an account): the
// owner closes it with the recovery key; for CLOSE_SECONDS of log time it
// can be restored, and everything in it read and downloaded, and nothing
// else; then it expires and everything that can be erased is.
//
// Three records, each in the users log:
// - `close-account`, signed by the account's root in force (the recovery
//   key): a device alone never closes an account, so a stolen device cannot.
//   Someone who lost the recovery key replaces it first (ask-root, a week's
//   wait every device can call off), then closes with the new one.
// - `restore-account`, by the root or any way of the account that may grant,
//   while the log's time is before the deadline.
// - `expire-account`, signed by nobody: the rules take it only once the log's
//   time is at or past the deadline, so nobody's key gives it any power. The
//   users Worker writes it itself at the first request or alarm after.
//
// Each carries the account's next closing number, so an old close is never
// taken again after a restore. Expiry is terminal: the account is removed
// from the names log's members (its names stay held for good) and its ways
// are dropped. Boxes erase its storage only once they see the expiry AND
// their own signed-time evidence (Roughtime) says 90 days passed since they
// first saw the close: the users Worker's clock alone never erases anything.

use commonty_accounts_core::log::{same_key, Key};
use commonty_accounts_core::policy::Purpose;

// 90 days of log time (David, 2026-12-19)
pub const CLOSE_SECONDS: u64 = 90 * 24 * 60 * 60;
// the reminder goes this long before the deadline
pub const REMIND_BEFORE: u64 = 7 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Close,
    Restore,
    Expire,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub account: Key,
    // the key that signed (the account's key itself for an expiry)
    pub by: Key,
    pub seq: u64,
    pub change: Change,
    // log time, the Worker's stamp (not signed)
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Open,
    // closed at `since` (log time) by the record at `index`
    Closed { since: u64, index: u64 },
    // and that close expired at `at`
    Expired { since: u64, index: u64, at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closing {
    pub account: Key,
    pub revision: u64,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    // the number is not the account's next
    Revision,
    // only the recovery key closes an account
    NotRoot,
    AlreadyClosed,
    NotClosed,
    // restored too late: the deadline has passed
    TooLate,
    // expired too soon: the deadline has not passed
    NotDue,
    Expired,
}

impl Status {
    // the deadline, while closed or after
    pub fn until(&self) -> Option<u64> {
        match self {
            Status::Open => None,
            Status::Closed { since, .. } | Status::Expired { since, .. } => Some(since.saturating_add(CLOSE_SECONDS)),
        }
    }
}

pub fn current(all: &[Closing], account: &Key) -> Closing {
    all.iter()
        .find(|c| same_key(&c.account, account))
        .copied()
        .unwrap_or(Closing { account: *account, revision: 0, status: Status::Open })
}

// What a closed account may still do: sign in and keep its ways in, read and
// download what it has, and have it kept whole meanwhile. Nothing new.
pub fn allows(status: Status, purpose: Purpose) -> bool {
    match status {
        Status::Open => true,
        Status::Closed { .. } => matches!(purpose, Purpose::CredentialMaintenance | Purpose::ReadExisting | Purpose::InternalRepair),
        Status::Expired { .. } => false,
    }
}

// The rules of one record, given the account's root in force (`root`), at
// log index `index`. Who else may sign a restore (a way that may grant) is
// checked by the caller with the sign-in rules.
pub fn advance(old: Closing, e: &Entry, root: &Key, index: u64) -> Result<Closing, Refused> {
    let next = old.revision.checked_add(1).ok_or(Refused::Revision)?;
    if e.seq != next {
        return Err(Refused::Revision);
    }
    let status = match (old.status, e.change) {
        (Status::Expired { .. }, _) => return Err(Refused::Expired),
        (Status::Open, Change::Close) => {
            if !same_key(&e.by, root) {
                return Err(Refused::NotRoot);
            }
            Status::Closed { since: e.at, index }
        }
        (Status::Closed { .. }, Change::Close) => return Err(Refused::AlreadyClosed),
        (Status::Open, _) => return Err(Refused::NotClosed),
        (Status::Closed { since, .. }, Change::Restore) => {
            if e.at >= since.saturating_add(CLOSE_SECONDS) {
                return Err(Refused::TooLate);
            }
            Status::Open
        }
        (Status::Closed { since, index: closed }, Change::Expire) => {
            if e.at < since.saturating_add(CLOSE_SECONDS) {
                return Err(Refused::NotDue);
            }
            Status::Expired { since, index: closed, at: e.at }
        }
    };
    Ok(Closing { account: old.account, revision: next, status })
}

pub fn set(all: &mut Vec<Closing>, c: Closing) {
    match all.iter_mut().find(|x| same_key(&x.account, &c.account)) {
        Some(x) => *x = c,
        None => all.push(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: Key = [1; 32];
    const DEVICE: Key = [2; 32];
    const A: Key = [9; 32];

    fn e(change: Change, by: Key, seq: u64, at: u64) -> Entry {
        Entry { account: A, by, seq, change, at }
    }

    fn open() -> Closing {
        current(&[], &A)
    }

    #[test]
    fn only_the_recovery_key_closes() {
        assert_eq!(advance(open(), &e(Change::Close, DEVICE, 1, 10), &ROOT, 5), Err(Refused::NotRoot));
        let c = advance(open(), &e(Change::Close, ROOT, 1, 10), &ROOT, 5).unwrap();
        assert_eq!(c.status, Status::Closed { since: 10, index: 5 });
        assert_eq!(c.status.until(), Some(10 + CLOSE_SECONDS));
    }

    #[test]
    fn restored_before_the_deadline_only_and_never_replayed() {
        let c = advance(open(), &e(Change::Close, ROOT, 1, 10), &ROOT, 5).unwrap();
        let late = 10 + CLOSE_SECONDS;
        assert_eq!(advance(c, &e(Change::Restore, DEVICE, 2, late), &ROOT, 6), Err(Refused::TooLate));
        let r = advance(c, &e(Change::Restore, DEVICE, 2, late - 1), &ROOT, 6).unwrap();
        assert_eq!(r.status, Status::Open);
        // the old close, sent again, is refused: its number is spent
        assert_eq!(advance(r, &e(Change::Close, ROOT, 1, late), &ROOT, 7), Err(Refused::Revision));
        assert!(advance(r, &e(Change::Close, ROOT, 3, late), &ROOT, 7).is_ok());
    }

    #[test]
    fn expiry_waits_for_the_deadline_and_is_final() {
        let c = advance(open(), &e(Change::Close, ROOT, 1, 10), &ROOT, 5).unwrap();
        let due = 10 + CLOSE_SECONDS;
        assert_eq!(advance(c, &e(Change::Expire, A, 2, due - 1), &ROOT, 6), Err(Refused::NotDue));
        let x = advance(c, &e(Change::Expire, A, 2, due), &ROOT, 6).unwrap();
        assert_eq!(x.status, Status::Expired { since: 10, index: 5, at: due });
        for change in [Change::Restore, Change::Close, Change::Expire] {
            assert_eq!(advance(x, &e(change, ROOT, 3, due), &ROOT, 7), Err(Refused::Expired));
        }
    }

    #[test]
    fn a_closed_account_reads_and_keeps_its_ways_and_nothing_else() {
        let closed = Status::Closed { since: 0, index: 0 };
        for p in [Purpose::CredentialMaintenance, Purpose::ReadExisting, Purpose::InternalRepair] {
            assert!(allows(closed, p));
            assert!(!allows(Status::Expired { since: 0, index: 0, at: 0 }, p));
        }
        for p in [Purpose::ContentWrite, Purpose::JobSubmit, Purpose::ManageContent, Purpose::FleetParticipation] {
            assert!(!allows(closed, p));
        }
    }

    #[test]
    fn nothing_but_a_close_starts_from_open() {
        assert_eq!(advance(open(), &e(Change::Restore, ROOT, 1, 10), &ROOT, 5), Err(Refused::NotClosed));
        assert_eq!(advance(open(), &e(Change::Expire, A, 1, u64::MAX), &ROOT, 5), Err(Refused::NotClosed));
    }
}

#[cfg(test)]
mod days {
    #[test]
    fn a_closed_account_has_ninety_days_and_is_reminded_a_week_before() {
        assert_eq!((super::CLOSE_SECONDS, super::REMIND_BEFORE), (7_776_000, 604_800));
    }
}

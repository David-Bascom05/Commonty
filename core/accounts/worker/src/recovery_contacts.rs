// Recovery contacts (docs/design/recovery-contacts.md): the log's steps.
// A person names one contact, who may look at what the person left in after
// asking and a wait. Every step carries the account's next number, so an
// old one never counts again.
//
// The log never says who the contact is: a naming holds a one-off key and a
// salted hash of the contact's account (`who`), and the contact's own key
// comes with its `accept`, so the device that named it can't act for it.
//
// The rules are `advance`, as in proofs/model/Accounts/Contacts.lean
// (`named'`): never early, whatever comes late or twice. The boxes keep a
// count of the wait of their own (storage-net's contact_wait.rs).
//
// The users Worker takes none of these steps until `CONTACTS` is "open":
// readers from before this refuse a log that holds one.

use commonty_accounts_core::log::{same_key, Key};
use sha2::{Digest, Sha256};

pub const DAY: u64 = 24 * 60 * 60;
// a naming counts after this long
pub const WEEK: u64 = 7 * DAY;
// the waits a person may choose, in days
pub const WAITS: [u16; 4] = [14, 30, 60, 90];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    // the one-off key that may accept, the hash of the contact's account, the wait
    Name { key: Key, who: Key, days: u16 },
    // the contact's own key from now on, and the key its part is sealed to
    Accept { key: Key, seal: Key },
    End,
    Ask,
    No,
    // the person opens it at once
    Open,
    // the contact opens it, the wait being over
    Take,
    Close,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub account: Key,
    // who signed: one of the account's ways or its recovery key, or the contact's key
    pub by: Key,
    pub seq: u64,
    pub change: Change,
    // log time, the Worker's stamp (not signed)
    pub at: u64,
}

impl Change {
    // the contact's steps: signed by its key, never by a way of the account
    pub fn by_contact(&self) -> bool {
        matches!(self, Change::Accept { .. } | Change::Ask | Change::Take)
    }

    // the person stops an ask or an opening: a box told one straight gives
    // nothing more for what came before it
    pub fn stops(&self) -> bool {
        matches!(self, Change::No | Change::Close | Change::End)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    // no ask counts before `not_before`
    Idle { not_before: u64 },
    // the ask's number and its log time
    Asked { ask: u64, since: u64 },
    // by the ask `k` once its wait was over, or by the person's own step `k`
    Opened { k: u64, by_person: bool, since: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    // the naming's own number: what is kept for a contact is kept for this one
    pub m: u64,
    pub by: Key,
    pub key: Key,
    pub who: Key,
    pub days: u16,
    pub since: u64,
    // the contact's own key, and the key its part is sealed to
    pub accepted: Option<(Key, Key)>,
    pub phase: Phase,
}

impl Named {
    pub fn wait(&self) -> u64 {
        u64::from(self.days) * DAY
    }

    pub fn counts_from(&self) -> u64 {
        self.since.saturating_add(WEEK)
    }

    // the contact's own key, once it accepted
    pub fn contact(&self) -> Option<Key> {
        self.accepted.map(|(k, _)| k)
    }

    // what is open now: for which step, and whether the person opened it
    pub fn opened(&self) -> Option<(u64, bool)> {
        match self.phase {
            Phase::Opened { k, by_person, .. } => Some((k, by_person)),
            _ => None,
        }
    }

    // when the contact may take, while it asks
    pub fn due(&self) -> Option<u64> {
        match self.phase {
            Phase::Asked { since, .. } => Some(since.saturating_add(self.wait())),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    pub account: Key,
    pub revision: u64,
    pub named: Option<Named>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    // the number is not the account's next
    Revision,
    Wait,
    // one contact at a time
    AlreadyNamed,
    NotNamed,
    AlreadyAccepted,
    NotAccepted,
    // not the contact's key
    NotContact,
    // the week of the naming is not over
    TooNew,
    // asked again before as long a wait has passed
    TooSoon,
    AlreadyAsked,
    NotAsked,
    // taken before the wait is over
    NotDue,
    AlreadyOpen,
    NotOpen,
}

pub fn current(all: &[Contact], account: &Key) -> Contact {
    all.iter()
        .find(|c| same_key(&c.account, account))
        .copied()
        .unwrap_or(Contact { account: *account, revision: 0, named: None })
}

pub fn set(all: &mut Vec<Contact>, c: Contact) {
    match all.iter_mut().find(|x| same_key(&x.account, &c.account)) {
        Some(x) => *x = c,
        None => all.push(c),
    }
}

// The rules of one step. Whether a person's step is signed by a way that
// may take it is the caller's check, with the sign-in rules; that a
// contact's is signed by the contact's key is checked here.
pub fn advance(old: Contact, e: &Entry) -> Result<Contact, Refused> {
    let next = old.revision.checked_add(1).ok_or(Refused::Revision)?;
    if e.seq != next {
        return Err(Refused::Revision);
    }
    if let Change::Name { key, who, days } = e.change {
        if old.named.is_some() {
            return Err(Refused::AlreadyNamed);
        }
        if !WAITS.contains(&days) {
            return Err(Refused::Wait);
        }
        let named = Named { m: next, by: e.by, key, who, days, since: e.at, accepted: None, phase: Phase::Idle { not_before: 0 } };
        return Ok(Contact { revision: next, named: Some(named), ..old });
    }
    let mut d = old.named.ok_or(Refused::NotNamed)?;
    let contact = |d: &Named| match d.contact() {
        None => Err(Refused::NotAccepted),
        Some(k) if same_key(&k, &e.by) => Ok(()),
        Some(_) => Err(Refused::NotContact),
    };
    let stopped = Phase::Idle { not_before: e.at.saturating_add(d.wait()) };
    d.phase = match e.change {
        Change::Name { .. } => return Err(Refused::AlreadyNamed),
        Change::Accept { key, seal } => {
            if d.accepted.is_some() {
                return Err(Refused::AlreadyAccepted);
            }
            if !same_key(&e.by, &d.key) {
                return Err(Refused::NotContact);
            }
            d.accepted = Some((key, seal));
            d.phase
        }
        Change::End => return Ok(Contact { revision: next, named: None, ..old }),
        Change::Ask => {
            contact(&d)?;
            let Phase::Idle { not_before } = d.phase else {
                return Err(Refused::AlreadyAsked);
            };
            if e.at < d.counts_from() {
                return Err(Refused::TooNew);
            }
            if e.at < not_before {
                return Err(Refused::TooSoon);
            }
            Phase::Asked { ask: next, since: e.at }
        }
        Change::No => match d.phase {
            Phase::Asked { .. } => stopped,
            _ => return Err(Refused::NotAsked),
        },
        Change::Open => {
            if d.accepted.is_none() {
                return Err(Refused::NotAccepted);
            }
            if e.at < d.counts_from() {
                return Err(Refused::TooNew);
            }
            if d.opened().is_some() {
                return Err(Refused::AlreadyOpen);
            }
            Phase::Opened { k: next, by_person: true, since: e.at }
        }
        Change::Take => {
            contact(&d)?;
            match d.phase {
                Phase::Asked { ask, since } => {
                    if e.at < since.saturating_add(d.wait()) {
                        return Err(Refused::NotDue);
                    }
                    Phase::Opened { k: ask, by_person: false, since: e.at }
                }
                Phase::Idle { .. } => return Err(Refused::NotAsked),
                Phase::Opened { .. } => return Err(Refused::AlreadyOpen),
            }
        }
        Change::Close => match d.phase {
            Phase::Opened { .. } => stopped,
            _ => return Err(Refused::NotOpen),
        },
    };
    Ok(Contact { revision: next, named: Some(d), ..old })
}

// The person acted with more than a word on this: the recovery key was
// replaced, or the account closed. A naming not counting yet ends; an ask
// ends and what is open closes, as by a "no". Its number moves, so a step
// signed before it is not taken after.
pub fn stop(old: Contact, at: u64) -> Contact {
    let Some(mut d) = old.named else { return old };
    let named = if at < d.counts_from() {
        None
    } else {
        if !matches!(d.phase, Phase::Idle { .. }) {
            d.phase = Phase::Idle { not_before: at.saturating_add(d.wait()) };
        }
        Some(d)
    };
    Contact { revision: old.revision.saturating_add(1), named, ..old }
}

// A way of the account is gone, or its removal is asked: a naming it made
// that doesn't count yet goes with it.
pub fn way_gone(old: Contact, way: &Key, at: u64) -> Contact {
    match old.named {
        Some(d) if same_key(&d.by, way) && at < d.counts_from() => {
            Contact { revision: old.revision.saturating_add(1), named: None, ..old }
        }
        _ => old,
    }
}

// Who the contact is, shown to the Worker and to each box and kept in no
// record: their account and the naming's salt, and one of their devices'
// signature of what is asked.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    #[serde(with = "in_hex")]
    pub account: Key,
    #[serde(with = "in_hex")]
    pub salt: Key,
    #[serde(with = "in_hex")]
    pub by: Key,
    #[serde(with = "in_hex")]
    pub signature: [u8; 64],
}

mod in_hex {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer, const N: usize>(b: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(b))
    }

    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(d: D) -> Result<[u8; N], D::Error> {
        let text = String::deserialize(d)?;
        let mut out = [0u8; N];
        hex::decode_to_slice(text, &mut out).map_err(D::Error::custom)?;
        Ok(out)
    }
}

const PROOF_DOMAIN: &[u8] = b"commonty-accounts-contact-proof/v1\0";

// what a device of the contact's signs: this fleet, whose contact they are,
// their own account, and the very thing asked
pub fn proof_bytes(owner: &Key, account: &Key, contact: &Key, message: &[u8]) -> Vec<u8> {
    let mut b = PROOF_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(contact);
    b.extend_from_slice(&Sha256::digest(message));
    b
}

const WHO_DOMAIN: &[u8] = b"commonty-accounts-contact-who/v1\0";

// Who a naming means, without saying it: a hash of the contact's account
// with a salt only the person's devices and the contact have.
pub fn who(owner: &Key, account: &Key, contact: &Key, salt: &Key) -> Key {
    let mut h = Sha256::new();
    h.update(WHO_DOMAIN);
    for k in [owner, account, contact, salt] {
        h.update(k);
    }
    h.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Key = [9; 32];
    const PHONE: Key = [1; 32];
    const FIRST: Key = [2; 32];
    const ANN: Key = [3; 32];
    const SEAL: Key = [4; 32];
    const WHO: Key = [5; 32];

    fn e(change: Change, by: Key, seq: u64, at: u64) -> Entry {
        Entry { account: A, by, seq, change, at }
    }

    fn name(days: u16) -> Change {
        Change::Name { key: FIRST, who: WHO, days }
    }

    // named on day 0 for 30 days, accepted
    fn ready() -> Contact {
        let c = advance(current(&[], &A), &e(name(30), PHONE, 1, 0)).unwrap();
        advance(c, &e(Change::Accept { key: ANN, seal: SEAL }, FIRST, 2, 0)).unwrap()
    }

    fn asked() -> Contact {
        advance(ready(), &e(Change::Ask, ANN, 3, 10 * DAY)).unwrap()
    }

    #[test]
    fn opens_only_after_the_wait() {
        let c = asked();
        assert_eq!(c.named.unwrap().due(), Some(40 * DAY));
        assert_eq!(advance(c, &e(Change::Take, ANN, 4, 40 * DAY - 1)), Err(Refused::NotDue));
        let o = advance(c, &e(Change::Take, ANN, 4, 40 * DAY)).unwrap();
        assert_eq!(o.named.unwrap().opened(), Some((3, false)));
    }

    #[test]
    fn only_the_waits_offered() {
        for days in [0, 1, 13, 15, 365] {
            assert_eq!(advance(current(&[], &A), &e(name(days), PHONE, 1, 0)), Err(Refused::Wait));
        }
        for days in WAITS {
            assert!(advance(current(&[], &A), &e(name(days), PHONE, 1, 0)).is_ok());
        }
    }

    #[test]
    fn a_naming_counts_after_a_week() {
        let c = ready();
        assert_eq!(advance(c, &e(Change::Ask, ANN, 3, WEEK - 1)), Err(Refused::TooNew));
        assert_eq!(advance(c, &e(Change::Open, PHONE, 3, WEEK - 1)), Err(Refused::TooNew));
        assert!(advance(c, &e(Change::Ask, ANN, 3, WEEK)).is_ok());
    }

    #[test]
    fn a_no_holds_the_next_ask_off_for_the_whole_wait() {
        let c = advance(asked(), &e(Change::No, PHONE, 4, 11 * DAY)).unwrap();
        assert_eq!(advance(c, &e(Change::Take, ANN, 5, 90 * DAY)), Err(Refused::NotAsked));
        assert_eq!(advance(c, &e(Change::Ask, ANN, 5, 41 * DAY - 1)), Err(Refused::TooSoon));
        assert!(advance(c, &e(Change::Ask, ANN, 5, 41 * DAY)).is_ok());
    }

    #[test]
    fn only_the_contact_s_own_key_asks_and_takes() {
        let c = ready();
        // the first key, which the naming device knew, is good once
        for by in [FIRST, PHONE, SEAL] {
            assert_eq!(advance(c, &e(Change::Ask, by, 3, 10 * DAY)), Err(Refused::NotContact));
            assert_eq!(advance(asked(), &e(Change::Take, by, 4, 99 * DAY)), Err(Refused::NotContact));
        }
        let again = Change::Accept { key: PHONE, seal: SEAL };
        assert_eq!(advance(c, &e(again, FIRST, 3, 1)), Err(Refused::AlreadyAccepted));
        let fresh = advance(current(&[], &A), &e(name(30), PHONE, 1, 0)).unwrap();
        assert_eq!(advance(fresh, &e(again, PHONE, 2, 1)), Err(Refused::NotContact));
        assert_eq!(advance(fresh, &e(Change::Ask, FIRST, 2, 10 * DAY)), Err(Refused::NotAccepted));
        assert_eq!(advance(fresh, &e(Change::Open, PHONE, 2, 10 * DAY)), Err(Refused::NotAccepted));
    }

    #[test]
    fn the_person_opens_at_once_and_closes() {
        let o = advance(ready(), &e(Change::Open, PHONE, 3, 8 * DAY)).unwrap();
        assert_eq!(o.named.unwrap().opened(), Some((3, true)));
        assert_eq!(advance(o, &e(Change::Open, PHONE, 4, 8 * DAY)), Err(Refused::AlreadyOpen));
        assert_eq!(advance(o, &e(Change::Take, ANN, 4, 99 * DAY)), Err(Refused::AlreadyOpen));
        let c = advance(o, &e(Change::Close, PHONE, 4, 9 * DAY)).unwrap();
        assert_eq!(c.named.unwrap().opened(), None);
        assert_eq!(advance(c, &e(Change::Ask, ANN, 5, 39 * DAY - 1)), Err(Refused::TooSoon));
        // the opening, sent again after the close: its number is spent
        assert_eq!(advance(c, &e(Change::Open, PHONE, 3, 9 * DAY)), Err(Refused::Revision));
    }

    #[test]
    fn one_at_a_time_and_an_end_ends_all() {
        let c = asked();
        assert_eq!(advance(c, &e(name(14), PHONE, 4, 11 * DAY)), Err(Refused::AlreadyNamed));
        let x = advance(c, &e(Change::End, PHONE, 4, 11 * DAY)).unwrap();
        assert_eq!(x.named, None);
        for change in [Change::Ask, Change::Take, Change::Open, Change::No, Change::Close, Change::End] {
            assert_eq!(advance(x, &e(change, ANN, 5, 99 * DAY)), Err(Refused::NotNamed));
        }
        assert!(advance(x, &e(name(14), PHONE, 5, 12 * DAY)).is_ok());
    }

    #[test]
    fn a_new_recovery_key_stops_an_ask_and_an_opening() {
        let c = stop(asked(), 20 * DAY);
        assert_eq!(c.named.unwrap().phase, Phase::Idle { not_before: 50 * DAY });
        // what was signed for the number before is not taken after
        assert_eq!(advance(c, &e(Change::Take, ANN, 4, 99 * DAY)), Err(Refused::Revision));
        let o = advance(ready(), &e(Change::Open, PHONE, 3, 8 * DAY)).unwrap();
        assert_eq!(stop(o, 9 * DAY).named.unwrap().opened(), None);
        // within the week of the naming, the naming goes
        assert_eq!(stop(ready(), WEEK - 1).named, None);
        assert!(stop(ready(), WEEK).named.is_some());
    }

    #[test]
    fn a_naming_goes_with_its_device_only_within_the_week() {
        assert_eq!(way_gone(ready(), &PHONE, WEEK - 1).named, None);
        assert!(way_gone(ready(), &PHONE, WEEK).named.is_some());
        assert_eq!(way_gone(ready(), &ANN, 1), ready());
    }

    #[test]
    fn the_hash_says_nobody_s_name() {
        let w = who(&A, &PHONE, &ANN, &SEAL);
        assert_ne!(w, who(&A, &PHONE, &ANN, &WHO));
        assert_ne!(w, who(&A, &PHONE, &FIRST, &SEAL));
        assert_ne!(w, who(&A, &FIRST, &ANN, &SEAL));
    }
}

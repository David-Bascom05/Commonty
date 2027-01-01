//! "Is this you?" (docs/design/accounts.md, Losing things): a vouched way's
//! removal of another waits a day, and the member's outside address is told,
//! with a link that only puts that removal on hold. The link is signed with
//! the users key and names the account, the way, who asked and when; it holds
//! that one ask, once, until the wait is over. A held removal is decided by
//! the recovery key alone (removed at once, or called off). While it is held,
//! the way asked of signs nothing here, and the way that asked grants,
//! redirects and removes nothing: a thief holding the owner's removal of a
//! stolen device keeps it waiting and silent, and a thief's removal of the
//! owner's device, held by the owner, leaves the thief's device frozen.
//! Nothing here approves, removes or recovers anything.

use crate::service::{Failure, Reply, Service, State, Writes};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use base64::Engine;
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::{self, Change, Pending, Step};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const HOLD_CONTEXT: &str = "commonty hold v1\n";
pub const PAGE_PATH: &str = "/v1/is-this-you";
// the pages run nothing, load nothing, post only here, and send the link nowhere
pub const PAGE_HEADERS: [(&str, &str); 4] = [
    ("content-type", "text/html; charset=utf-8"),
    ("content-security-policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"),
    ("referrer-policy", "no-referrer"),
    ("cache-control", "no-store"),
];

const ASK_PAGE: &str = include_str!("pages/is-this-you.html");
const DONE_PAGE: &str = include_str!("pages/held.html");
const GONE_PAGE: &str = include_str!("pages/hold-gone.html");

// one ask put on hold: kept while it waits, and until its link expires, so
// the link holds at most once
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    #[serde(with = "hexkey")]
    pub account: Key,
    #[serde(with = "hexkey")]
    pub key: Key,
    #[serde(with = "hexkey")]
    pub by: Key,
    pub since: u64,
    pub expires: u64,
    // its ask has gone (done, called off): kept until the link expires so the
    // link holds nothing again, and holding nothing meanwhile
    #[serde(default)]
    pub dead: bool,
}

// what a link names: the ask, and until when it holds
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub account: Key,
    pub key: Key,
    pub by: Key,
    pub since: u64,
    pub expires: u64,
}

impl Ask {
    fn bytes(&self) -> Vec<u8> {
        let mut b = HOLD_CONTEXT.as_bytes().to_vec();
        b.extend_from_slice(&self.account);
        b.extend_from_slice(&self.key);
        b.extend_from_slice(&self.by);
        b.extend_from_slice(&self.since.to_be_bytes());
        b.extend_from_slice(&self.expires.to_be_bytes());
        b
    }

    fn same(&self, h: &Held) -> bool {
        h.account == self.account && h.key == self.key && h.by == self.by && h.since == self.since
    }
}

pub fn token(users: &ed25519_dalek::SigningKey, ask: &Ask) -> String {
    let sig = users.sign(&ask.bytes());
    let mut b = ask.bytes()[HOLD_CONTEXT.len()..].to_vec();
    b.extend_from_slice(&sig.to_bytes());
    B64URL.encode(b)
}

// the ask a link names, if the users key signed it
pub fn read_token(users: &VerifyingKey, t: &str) -> Option<Ask> {
    if t.len() > 400 {
        return None;
    }
    let b = B64URL.decode(t).ok()?;
    if b.len() != 32 * 3 + 16 + 64 {
        return None;
    }
    let k = |i: usize| -> Key { b[i..i + 32].try_into().unwrap_or([0; 32]) };
    let n = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().unwrap_or([0; 8]));
    let ask = Ask { account: k(0), key: k(32), by: k(64), since: n(96), expires: n(104) };
    let sig = Signature::from_slice(&b[112..]).ok()?;
    users.verify_strict(&ask.bytes(), &sig).ok()?;
    Some(ask)
}

// the removal still asked as the link names it
fn current(state: &State, ask: &Ask) -> Option<Pending> {
    let a = signin::find(&state.signin, &ask.account)?;
    let p = signin::pending_of(&state.signin.accounts[a].pending, &ask.key)?;
    (p.by == ask.by && p.since == ask.since).then_some(p)
}

// a removal asked by a vouched way (or one it added): these are held by email
pub fn holdable(state: &State, account: &Key, p: &Pending) -> bool {
    match signin::find(&state.signin, account) {
        Some(a) => !p.contestable && p.by != state.signin.accounts[a].root && p.wait == signin::DAY,
        None => false,
    }
}

fn escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&#39;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn page(status: u16, body: String) -> Reply {
    Reply { status, body, writes: Writes::default(), events: Vec::new(), page: None, need: Vec::new(), list: None, retry_after: None }
}

pub fn at_utc(t: u64) -> String {
    let days = (t / 86400) as i64;
    let secs = t % 86400;
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

impl Service {
    // the link's page: what is asked, and one button. Opening it holds
    // nothing (mail scanners open links); the button does.
    pub fn hold_page(&self, query: Option<&str>, now: u64) -> Reply {
        let t = query.and_then(|q| q.split('&').find_map(|p| p.strip_prefix("t="))).unwrap_or("");
        let Some(ask) = self.mail.as_ref().and_then(|m| read_token(&m.users.verifying_key(), t)) else {
            return page(404, GONE_PAGE.to_string());
        };
        // (a link whose ask is gone is spent, even if asked again the same second)
        if now >= ask.expires || current(self.state(), &ask).is_none() || self.held.values().any(|h| h.dead && ask.same(h)) {
            return page(410, GONE_PAGE.to_string());
        }
        if self.held.values().any(|h| ask.same(h)) {
            return page(200, DONE_PAGE.to_string());
        }
        let username = self.state().username(&ask.account).unwrap_or_default();
        page(
            200,
            ASK_PAGE
                .replace("{{username}}", &escape(&username))
                .replace("{{when}}", &escape(&at_utc(ask.since.saturating_add(signin::DAY))))
                .replace("{{token}}", &escape(t)),
        )
    }

    // the button: holds the ask the link names, once
    pub fn hold_removal(&mut self, body: &[u8], now: u64) -> Reply {
        let form = std::str::from_utf8(body).unwrap_or("");
        let t = form.split('&').find_map(|p| p.strip_prefix("t=")).unwrap_or("");
        let Some(ask) = self.mail.as_ref().and_then(|m| read_token(&m.users.verifying_key(), t)) else {
            return page(404, GONE_PAGE.to_string());
        };
        // (a link whose ask is gone is spent, even if asked again the same second)
        if now >= ask.expires || current(self.state(), &ask).is_none() || self.held.values().any(|h| h.dead && ask.same(h)) {
            return page(410, GONE_PAGE.to_string());
        }
        if self.held.values().any(|h| ask.same(h)) {
            return page(200, DONE_PAGE.to_string());
        }
        let h = Held { account: ask.account, key: ask.key, by: ask.by, since: ask.since, expires: ask.expires, dead: false };
        let n = self.next_held;
        self.next_held += 1;
        let mut r = page(200, DONE_PAGE.to_string());
        r.writes.put.insert(held_key(n), serde_json::to_string(&h).unwrap_or_default());
        self.held.insert(n, h);
        r
    }

    // a held ask is decided by the recovery key alone
    pub(crate) fn held_refuses(&self, state: &State, step: &Step) -> Result<(), Failure> {
        let Change::Remove(k) = step.change else {
            return Ok(());
        };
        let Some(a) = signin::find(&state.signin, &step.account) else {
            return Ok(());
        };
        if step.by == state.signin.accounts[a].root {
            return Ok(());
        }
        let Some(p) = signin::pending_of(&state.signin.accounts[a].pending, &k) else {
            return Ok(());
        };
        let ask = Ask { account: step.account, key: k, by: p.by, since: p.since, expires: 0 };
        if self.held.values().any(|h| !h.dead && ask.same(h)) {
            return Err(Failure::Held);
        }
        Ok(())
    }

    // what `by` may do on `account`, holds included: the core's one table
    // (signin::may, accounts.md, Who may do what)
    pub(crate) fn permits(&self, state: &State, account: &Key, by: &Key, power: signin::Power) -> Result<(), Failure> {
        permits(state, self.held.values(), account, by, power)
    }

    // holds of asks no longer waiting, whose links have expired: gone
    pub(crate) fn held_prune(&mut self, now: u64, w: &mut Writes) {
        let state = self.state().clone();
        let mut gone = Vec::new();
        let mut died = Vec::new();
        for (n, h) in &self.held {
            let ask = Ask { account: h.account, key: h.key, by: h.by, since: h.since, expires: h.expires };
            if current(&state, &ask).is_none() {
                if now >= h.expires {
                    gone.push(*n);
                } else if !h.dead {
                    died.push(*n);
                }
            }
        }
        for n in gone {
            self.held.remove(&n);
            w.put.remove(&held_key(n));
            w.delete.push(held_key(n));
        }
        // an ask gone holds nothing more, even one asked again the same second
        for n in died {
            if let Some(h) = self.held.get_mut(&n) {
                h.dead = true;
                w.put.insert(held_key(n), serde_json::to_string(h).unwrap_or_default());
            }
        }
    }

    pub fn held(&self) -> Vec<Held> {
        self.held.values().cloned().collect()
    }
}

mod hexkey {
    use commonty_accounts_core::log::Key;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(k: &Key, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(k))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Key, D::Error> {
        let t = String::deserialize(d)?;
        let mut k = [0u8; 32];
        hex::decode_to_slice(t, &mut k).map_err(serde::de::Error::custom)?;
        Ok(k)
    }
}

pub fn held_key(n: u64) -> String {
    format!("q:{n:020}")
}

// the hold of an ask, as the app shows it: on hold, or not
pub fn is_held(held: &[Held], account: &Key, p: &Pending) -> bool {
    held.iter().any(|h| h.account == *account && h.key == p.key && h.by == p.by && h.since == p.since)
}

// Shared by the account, access-record and MLS endpoints after authentication.
pub(crate) fn permits<'a>(
    state: &State,
    held: impl Iterator<Item = &'a Held>,
    account: &Key,
    by: &Key,
    power: signin::Power,
) -> Result<(), Failure> {
    let holds: Vec<signin::HoldRef> = held
        .filter(|h| h.account == *account && !h.dead)
        .map(|h| signin::HoldRef { key: h.key, by: h.by, since: h.since })
        .collect();
    signin::may_in(&state.signin, account, &holds, by, power).map_err(Failure::SignIn)
}

#[cfg(test)]
mod links {
    use super::*;

    const ACCOUNT: Key = [1; 32];
    const KEY: Key = [2; 32];
    const BY: Key = [3; 32];
    const ROOT: Key = [4; 32];

    // an account with one removal asked by a vouched way at 100
    fn asked() -> (State, Ask) {
        let mut s = State::new([6; 32]);
        let pending = Pending { key: KEY, since: 100, by: BY, wait: signin::DAY, contestable: false, disputed: false };
        s.signin.accounts.push(signin::Ways { account: ACCOUNT, root: ROOT, storage: ROOT, ways: vec![], removed: vec![], last: 0,
            vouched: vec![], pending: vec![pending], vouched_adds: 0, other_adds: 0, rotations: 0, asked_at: 0, endorsed: vec![],
            contested: vec![], asks: vec![], root_ask: None });
        (s, Ask { account: ACCOUNT, key: KEY, by: BY, since: 100, expires: 1000 })
    }

    #[test]
    fn a_link_holds_only_the_ask_it_names() {
        let (s, ask) = asked();
        assert!(current(&s, &ask).is_some());
        assert!(current(&s, &Ask { by: ROOT, ..ask }).is_none());
        assert!(current(&s, &Ask { since: 101, ..ask }).is_none());
        assert!(current(&s, &Ask { key: BY, ..ask }).is_none());
    }

    #[test]
    fn only_a_vouched_ways_ask_is_held_by_email() {
        let (s, _) = asked();
        let p = s.signin.accounts[0].pending[0];
        assert!(holdable(&s, &ACCOUNT, &p));
        assert!(!holdable(&s, &KEY, &p));
        for other in [Pending { contestable: true, ..p }, Pending { by: ROOT, ..p }, Pending { wait: signin::WAIT, ..p }] {
            assert!(!holdable(&s, &ACCOUNT, &other), "{other:?}");
        }
    }

    #[test]
    fn times_as_dates() {
        assert_eq!(at_utc(0), "1970-01-01 00:00");
        assert_eq!(at_utc(951_782_400), "2000-02-29 00:00");
        assert_eq!(at_utc(1_798_761_599), "2026-12-31 23:59");
        assert_eq!(at_utc(1_800_000_000), "2027-01-15 08:00");
        // the last day of an era's last year
        assert_eq!(at_utc(13_574_563_200), "2400-02-29 00:00");
        assert_eq!(at_utc(4_107_542_400), "2100-03-01 00:00");
    }
}

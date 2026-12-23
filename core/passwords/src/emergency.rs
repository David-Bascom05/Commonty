//! Emergency access (passwords.md, Emergency access): a member names someone who
//! may see their passwords after a wait, unless the member refuses in time. The
//! vault's current key is split in two shares that need each other; each is
//! sealed to the grantee's devices and given to a different holder, one on the
//! boxes and one on the users Worker (Cloudflare). The wait is by signed time
//! (the Worker's log time; for the boxes two Roughtime answers). Skipping the
//! wait takes the grantee together with a box and the Worker; neither alone
//! can, and neither holds anything it can read.
//!
//! This file is the rules both holders keep (`Holder`, with `MemoryHolder` as
//! their reference form, which the real holders are tested against), and the
//! member's and grantee's sides of the escrow. Verifying who signed a request
//! or a refusal (an account chain) is the caller's; these rules take it as done

use crate::crypto::{random, rsa_encrypt, same, EncString, RsaKey};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Mutex;

/// The waits a member may pick, in days, and the default
pub const WAIT_DAYS: RangeInclusive<u32> = 1..=90;
pub const DEFAULT_WAIT_DAYS: u32 = 7;
const DAY_MS: i64 = 86_400_000;

/// Two shares, either of which alone is random bytes
pub fn split(key: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut a = vec![0u8; key.len()];
    for chunk in a.chunks_mut(32) {
        chunk.copy_from_slice(&random::<32>()[..chunk.len()]);
    }
    let b: Vec<u8> = key.iter().zip(&a).map(|(k, x)| k ^ x).collect();
    (a, b)
}

pub fn join(a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    (a.len() == b.len() && !a.is_empty()).then(|| a.iter().zip(b).map(|(x, y)| x ^ y).collect())
}

/// A share sealed to each of the grantee's devices (their keys from their signed chain)
pub fn seal_share(share: &[u8], devices: &[Vec<u8>]) -> Result<Vec<String>, String> {
    if devices.is_empty() {
        return Err("the grantee has no device to seal to".into());
    }
    devices.iter().map(|d| rsa_encrypt(d, share).map(|e| e.to_string()).map_err(|e| e.to_string())).collect()
}

/// The grantee's device opening the share sealed to it
pub fn open_share(sealed: &[String], key: &RsaKey) -> Result<Vec<u8>, String> {
    for s in sealed {
        if let Ok(e) = s.parse::<EncString>() {
            if let Ok(p) = key.decrypt(&e) {
                return Ok(p.to_vec());
            }
        }
    }
    Err("no share here is sealed to this device".into())
}

/// What a holder knows of time. The users Worker has its own log's time; the boxes
/// have Roughtime: a challenge answered gives a window the true time is in
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Time {
    /// the Worker's log time, ms
    Worker(i64),
    /// a Roughtime answer: the time is no earlier than `earliest` and no later than `latest`
    Boxes { earliest: i64, latest: i64 },
}

impl Time {
    fn valid(&self) -> bool {
        match *self {
            Time::Worker(t) => t > 0,
            Time::Boxes { earliest, latest } => earliest > 0 && earliest <= latest,
        }
    }

    /// Whether at least `wait_ms` passed from `self` (the request) to `now`: for
    /// the boxes the second answer's earliest bound must be past the first's
    /// latest by the wait, so neither answer's slack can shorten it
    fn waited(&self, now: &Time, wait_ms: i64) -> bool {
        match (*self, *now) {
            (Time::Worker(a), Time::Worker(b)) => b.checked_sub(a).is_some_and(|d| d >= wait_ms),
            (Time::Boxes { latest, .. }, Time::Boxes { earliest, .. }) => earliest.checked_sub(latest).is_some_and(|d| d >= wait_ms),
            _ => false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NoGrant,
    NoRequest,
    TooEarly,
    Refused,
    Ended,
    BadTime,
    AlreadyRequested,
}

/// One holder's side: it keeps a sealed share, starts the wait when the grantee
/// asks, ends it when the member refuses, and releases the share only when the wait
/// has passed. The real holders (a box, the users Worker) keep exactly these rules
pub trait Holder: Send + Sync {
    /// The grant's share, as sealed to the grantee's devices
    fn keep(&self, grant: &str, wait_days: u32, sealed: Vec<String>) -> Result<(), Refused>;
    /// The grantee asked, at `at`
    fn request(&self, grant: &str, at: Time) -> Result<(), Refused>;
    /// The member's device refused: the request ends, for good
    fn refuse(&self, grant: &str) -> Result<(), Refused>;
    /// The grant ended (by the member): the share is deleted
    fn end(&self, grant: &str);
    /// The share, when the wait has passed by signed time `now`
    fn release(&self, grant: &str, now: Time) -> Result<Vec<String>, Refused>;
}

struct Entry {
    wait_ms: i64,
    sealed: Vec<String>,
    asked: Option<Time>,
    refused: bool,
}

#[derive(Default)]
pub struct MemoryHolder(Mutex<BTreeMap<String, Entry>>);

impl MemoryHolder {
    fn with<R>(&self, grant: &str, f: impl FnOnce(&mut Entry) -> Result<R, Refused>) -> Result<R, Refused> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(m.get_mut(grant).ok_or(Refused::NoGrant)?)
    }

    /// What the holder keeps, for tests: nothing but sealed bytes and times
    pub fn holds(&self, grant: &str) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).contains_key(grant)
    }
}

impl Holder for MemoryHolder {
    fn keep(&self, grant: &str, wait_days: u32, sealed: Vec<String>) -> Result<(), Refused> {
        if !WAIT_DAYS.contains(&wait_days) || sealed.is_empty() || grant.is_empty() || grant.len() > 100 {
            return Err(Refused::NoGrant);
        }
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // a new epoch's share replaces the old; a request already made stands, a refusal too
        match m.get_mut(grant) {
            Some(e) => {
                e.sealed = sealed;
                e.wait_ms = wait_days as i64 * DAY_MS;
            }
            None => {
                m.insert(grant.to_string(), Entry { wait_ms: wait_days as i64 * DAY_MS, sealed, asked: None, refused: false });
            }
        }
        Ok(())
    }

    fn request(&self, grant: &str, at: Time) -> Result<(), Refused> {
        if !at.valid() {
            return Err(Refused::BadTime);
        }
        self.with(grant, |e| {
            if e.refused {
                return Err(Refused::Refused);
            }
            if e.asked.is_some() {
                return Err(Refused::AlreadyRequested);
            }
            e.asked = Some(at);
            Ok(())
        })
    }

    fn refuse(&self, grant: &str) -> Result<(), Refused> {
        self.with(grant, |e| {
            e.refused = true;
            Ok(())
        })
    }

    fn end(&self, grant: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(grant);
    }

    fn release(&self, grant: &str, now: Time) -> Result<Vec<String>, Refused> {
        if !now.valid() {
            return Err(Refused::BadTime);
        }
        self.with(grant, |e| {
            if e.refused {
                return Err(Refused::Refused);
            }
            let asked = e.asked.ok_or(Refused::NoRequest)?;
            if !asked.waited(&now, e.wait_ms) {
                return Err(Refused::TooEarly);
            }
            Ok(e.sealed.clone())
        })
    }
}

/// What the app around gives: the two holders, the vault's current key, the grantee's
/// device keys (from their signed account chain) and the requests the member's devices
/// have heard of on the feed
pub trait Emergency: Send + Sync {
    fn boxes(&self) -> std::sync::Arc<dyn Holder>;
    fn worker(&self) -> std::sync::Arc<dyn Holder>;
    /// The `vault` namespace's current epoch key
    fn vault_key(&self) -> Result<Vec<u8>, String>;
    /// Moves the `vault` namespace to a new epoch (what removing anyone does): what
    /// a grantee was given of the old one ends with it
    fn rotate_vault_key(&self) -> Result<(), String>;
    /// The keys of a member's devices, SubjectPublicKeyInfo DER
    fn devices(&self, account: &str) -> Result<Vec<Vec<u8>>, String>;
    /// Requests to see this member's passwords: (grant, grantee, asked at ms)
    fn requests(&self) -> Vec<(String, String, i64)>;
}

/// The member's device making a grant: the vault key split, each half sealed to the
/// grantee's devices and kept by its holder. Run again for each new epoch
pub fn grant(grant: &str, wait_days: u32, vault_key: &[u8], grantee_devices: &[Vec<u8>], boxes: &dyn Holder, worker: &dyn Holder) -> Result<(), String> {
    if !WAIT_DAYS.contains(&wait_days) {
        return Err("a wait of 1 to 90 days".into());
    }
    let (a, b) = split(vault_key);
    let (sa, sb) = (seal_share(&a, grantee_devices)?, seal_share(&b, grantee_devices)?);
    boxes.keep(grant, wait_days, sa).map_err(|e| format!("the boxes: {e:?}"))?;
    worker.keep(grant, wait_days, sb).map_err(|e| format!("the users Worker: {e:?}"))?;
    Ok(())
}

/// The grantee's device, with both shares released to it, joining them
pub fn read(boxes_share: &[String], worker_share: &[String], key: &RsaKey) -> Result<Vec<u8>, String> {
    let (a, b) = (open_share(boxes_share, key)?, open_share(worker_share, key)?);
    join(&a, &b).ok_or_else(|| "the shares do not fit".to_string())
}

/// Whether two keys are equal (for tests and for callers that check a joined key)
pub fn key_is(a: &[u8], b: &[u8]) -> bool {
    same(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = DAY_MS;

    struct Setup {
        boxes: MemoryHolder,
        worker: MemoryHolder,
        key: Vec<u8>,
        grantee: RsaKey,
    }

    fn setup() -> Setup {
        let s = Setup { boxes: MemoryHolder::default(), worker: MemoryHolder::default(), key: random::<32>().to_vec(), grantee: RsaKey::new().unwrap() };
        grant("g1", 7, &s.key, &[s.grantee.public_spki()], &s.boxes, &s.worker).unwrap();
        s
    }

    fn at(t: i64) -> (Time, Time) {
        // the boxes' window is a minute wide either side
        (Time::Worker(t), Time::Boxes { earliest: t - 60_000, latest: t + 60_000 })
    }

    #[test]
    fn a_share_alone_is_nothing() {
        let (a, b) = split(&[7u8; 32]);
        assert_ne!(a, vec![7u8; 32]);
        assert_ne!(b, vec![7u8; 32]);
        assert_eq!(join(&a, &b).unwrap(), vec![7u8; 32]);
        // two splits of one key do not share their halves
        let (c, _) = split(&[7u8; 32]);
        assert_ne!(a, c);
        assert!(join(&a, &b[..16]).is_none());
        assert!(join(&[], &[]).is_none());
    }

    #[test]
    fn after_the_wait_both_release_and_the_grantee_reads() {
        let s = setup();
        let t0 = 1_000_000_000_000;
        let (w0, b0) = at(t0);
        s.worker.request("g1", w0).unwrap();
        s.boxes.request("g1", b0).unwrap();
        // a day short of the wait, nothing is out; just past it, both are
        let (w, b) = at(t0 + 6 * DAY);
        assert_eq!(s.worker.release("g1", w), Err(Refused::TooEarly));
        assert_eq!(s.boxes.release("g1", b), Err(Refused::TooEarly));
        let (w, b) = at(t0 + 7 * DAY + 130_000);
        let (ws, bs) = (s.worker.release("g1", w).unwrap(), s.boxes.release("g1", b).unwrap());
        assert!(key_is(&read(&bs, &ws, &s.grantee).unwrap(), &s.key));
        // another device's key opens nothing
        assert!(read(&bs, &ws, &RsaKey::new().unwrap()).is_err());
    }

    #[test]
    fn the_boxes_window_cannot_shorten_the_wait() {
        let s = setup();
        let t0 = 1_000_000_000_000;
        s.boxes.request("g1", Time::Boxes { earliest: t0 - 1000, latest: t0 + 1000 }).unwrap();
        // the second answer's earliest bound must be past the first's latest by the whole wait
        let wait = 7 * DAY;
        assert_eq!(s.boxes.release("g1", Time::Boxes { earliest: t0 + 1000 + wait - 1, latest: t0 + wait + 9000 }), Err(Refused::TooEarly));
        assert!(s.boxes.release("g1", Time::Boxes { earliest: t0 + 1000 + wait, latest: t0 + wait + 9000 }).is_ok());
        // a wider window than that earns nothing: only the earliest bound counts
        assert_eq!(s.boxes.release("g1", Time::Boxes { earliest: t0, latest: t0 + 30 * DAY }), Err(Refused::TooEarly));
    }

    #[test]
    fn nothing_without_a_request_or_in_the_wrong_kind_of_time() {
        let s = setup();
        let (w, b) = at(1_000_000_000_000 + 99 * DAY);
        assert_eq!(s.worker.release("g1", w), Err(Refused::NoRequest));
        assert_eq!(s.boxes.release("g1", b), Err(Refused::NoRequest));
        s.worker.request("g1", Time::Worker(1_000_000_000_000)).unwrap();
        // the Worker's wait is not answered with the boxes' kind of time, nor the reverse
        assert_eq!(s.worker.release("g1", b), Err(Refused::TooEarly));
        // a time that goes backwards is no time
        assert_eq!(s.worker.release("g1", Time::Worker(1_000_000_000_000 - DAY)), Err(Refused::TooEarly));
        assert_eq!(s.worker.release("g1", Time::Worker(0)), Err(Refused::BadTime));
        assert_eq!(s.worker.release("g1", Time::Boxes { earliest: 9, latest: 5 }), Err(Refused::BadTime));
        assert_eq!(s.worker.request("g1", Time::Worker(-5)), Err(Refused::BadTime));
        assert_eq!(s.worker.release("nope", w), Err(Refused::NoGrant));
    }

    #[test]
    fn a_refusal_before_both_are_out_ends_it() {
        let s = setup();
        let t0 = 1_000_000_000_000;
        let (w0, b0) = at(t0);
        s.worker.request("g1", w0).unwrap();
        s.boxes.request("g1", b0).unwrap();
        // the Worker's wait is over and it releases; the member refuses before the boxes'
        let (w, b) = at(t0 + 7 * DAY + 130_000);
        let ws = s.worker.release("g1", w).unwrap();
        s.boxes.refuse("g1").unwrap();
        s.worker.refuse("g1").unwrap();
        assert_eq!(s.boxes.release("g1", b), Err(Refused::Refused));
        // the one share that got out is random bytes: it opens nothing alone
        assert!(open_share(&ws, &s.grantee).is_ok());
        assert!(read(&ws, &ws, &s.grantee).is_err() || !key_is(&read(&ws, &ws, &s.grantee).unwrap(), &s.key));
        // and a refused grant stays refused: no new request starts it again
        assert_eq!(s.worker.request("g1", w0), Err(Refused::Refused));
        assert_eq!(s.worker.release("g1", w), Err(Refused::Refused));
    }

    #[test]
    fn one_request_at_a_time_and_a_new_epoch_keeps_the_wait() {
        let s = setup();
        let t0 = 1_000_000_000_000;
        s.worker.request("g1", Time::Worker(t0)).unwrap();
        assert_eq!(s.worker.request("g1", Time::Worker(t0 + DAY)), Err(Refused::AlreadyRequested));
        // a new epoch: the shares are sealed again; the request made stands
        let new_key = random::<32>().to_vec();
        grant("g1", 7, &new_key, &[s.grantee.public_spki()], &s.boxes, &s.worker).unwrap();
        let ws = s.worker.release("g1", Time::Worker(t0 + 7 * DAY)).unwrap();
        s.boxes.request("g1", Time::Boxes { earliest: t0, latest: t0 }).unwrap();
        let bs = s.boxes.release("g1", Time::Boxes { earliest: t0 + 7 * DAY, latest: t0 + 7 * DAY }).unwrap();
        assert!(key_is(&read(&bs, &ws, &s.grantee).unwrap(), &new_key));
    }

    #[test]
    fn ending_a_grant_deletes_both_shares_and_the_waits_are_bounded() {
        let s = setup();
        s.worker.end("g1");
        s.boxes.end("g1");
        assert!(!s.worker.holds("g1") && !s.boxes.holds("g1"));
        assert_eq!(s.worker.request("g1", Time::Worker(5)), Err(Refused::NoGrant));
        for bad in [0, 91, 1000] {
            assert!(grant("g2", bad, &s.key, &[s.grantee.public_spki()], &s.boxes, &s.worker).is_err(), "{bad}");
        }
        assert!(grant("g2", 90, &s.key, &[], &s.boxes, &s.worker).is_err(), "a grantee with no device");
        assert!(!s.boxes.holds("g2"));
    }
}

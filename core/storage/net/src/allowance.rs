// A box's side of allowance tokens (docs/design/addresses.md, Copies across
// homes): a member pays for a copy of a service on a box that is not their
// own with anonymous one-time tokens the users Worker issued their account
// (commonty_accounts_worker::allowance). The box takes the copy for the
// tokens at once and has them checked for reuse every hour, in batches of
// a fixed size padded with dummies, the real ones in random places: the
// Worker learns neither which account paid, nor which copy, nor how many
// copies the box took. A copy whose tokens come back invalid or spent
// before is handed back for the caller to drop and decline.
//
// Kept on the box's disk (written aside, renamed), so a restart loses no
// check: the tokens waiting, the tokens taken this month and last (a token
// is never taken twice here), and the copies refused not yet handed back.
//
// It fails closed: a token not checked within DEADLINE of being taken (the
// Worker away, or refusing the box) refuses its copy, and while checks keep
// failing no new copy is taken. The month's key as this box read it from
// the Worker is kept too: a member's device makes tokens only under a key a
// box saw (commonty_accounts::Users::token_issue), so the Worker cannot
// give one account a key of its own to tell its tokens apart.
use crate::wire::{hex, now, Key};
use commonty_accounts_worker::allowance::{self as al, Token};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

pub const FILE: &str = "allowance.json";
// what `version` says once entries name copy ids
pub const VERSION: u32 = 2;
// a check at most this often (seconds)
pub const EVERY: u64 = 60 * 60;
// a token not checked by then refuses its copy: three hourly tries
pub const DEADLINE: u64 = 3 * EVERY;
// after this many failed checks in a row, no new copy is taken
pub const FAILING: u32 = 3;

// how many units a copy of this size takes a month
pub fn units(cpu_millis: u64, memory: u64) -> u32 {
    al::units(cpu_millis, memory)
}

// This box's entry in the storage Worker's signed boxes list, as the users
// Worker checks it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxEntry {
    pub name: String,
    pub key: Key,
    pub at: u64,
    pub sig: [u8; 64],
}

// the entry for `key` in the boxes list's text as the storage Worker sent
// it (listed.rs keeps it); the users Worker checks its signature
pub fn own_entry(boxes_text: &str, key: &Key) -> Option<BoxEntry> {
    let v: Value = serde_json::from_str(boxes_text).ok()?;
    let want = hex(key);
    v["boxes"].as_array()?.iter().filter(|e| e["key"].as_str() == Some(want.as_str())).find_map(|e| {
        let mut sig = [0u8; 64];
        hex::decode_to_slice(e["sig"].as_str()?, &mut sig).ok()?;
        Some(BoxEntry { name: e["name"].as_str()?.to_string(), key: *key, at: e["at"].as_u64()?, sig })
    })
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
struct State {
    // tokens waiting for a check, with the copy each paid for and when it
    // was taken
    pending: Vec<(Key, String, u64)>,
    // every token taken here whose month still counts
    held: BTreeSet<String>,
    // copies a check refused, not yet handed back
    refused: BTreeSet<Key>,
    // when a check last went out
    last: u64,
    // checks failed in a row, and copies refused because a check never came
    failures: u32,
    refused_on_error: u64,
    // the month's key as the Worker gave it to this box, by month
    keys: BTreeMap<u32, [u8; 32]>,
    // VERSION once the entries name copies by member and service
    // (copies::copy_id); below it, a file from before that, its entries
    // named by the service's id alone, until Copies::migrate_payment
    version: u32,
}

fn key_of(s: &str) -> Option<Key> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    Some(k)
}

impl State {
    fn to_json(&self) -> Value {
        json!({
            "pending": self.pending.iter().map(|(c, t, at)| json!([hex(c), t, at])).collect::<Vec<_>>(),
            "failures": self.failures,
            "refused_on_error": self.refused_on_error,
            "keys": self.keys.iter().map(|(m, k)| json!([m, hex(k)])).collect::<Vec<_>>(),
            "held": self.held,
            "refused": self.refused.iter().map(|c| hex(c)).collect::<Vec<_>>(),
            "last": self.last,
            "version": self.version,
        })
    }

    fn from_json(v: &Value) -> State {
        let strs = |x: &Value| -> Vec<String> { x.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect() };
        State {
            pending: v["pending"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| Some((key_of(p[0].as_str()?)?, p[1].as_str()?.to_string(), p[2].as_u64().unwrap_or(0))))
                .collect(),
            held: strs(&v["held"]).into_iter().collect(),
            refused: strs(&v["refused"]).iter().filter_map(|s| key_of(s)).collect(),
            last: v["last"].as_u64().unwrap_or(0),
            failures: v["failures"].as_u64().unwrap_or(0) as u32,
            refused_on_error: v["refused_on_error"].as_u64().unwrap_or(0),
            keys: v["keys"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| Some((p[0].as_u64()? as u32, key_of(p[1].as_str()?)?)))
                .collect(),
            // a file written before there was a version is from before
            version: v["version"].as_u64().unwrap_or(1) as u32,
        }
    }
}

// one check's entries, and the copy and token at each real place
type Batch = (Vec<String>, BTreeMap<usize, (Key, String)>);

pub struct Allowance {
    path: PathBuf,
    state: Mutex<State>,
    // when the month's key was last asked for
    asked: Mutex<Option<u64>>,
}

fn random_index(n: usize) -> usize {
    let mut r = [0u8; 8];
    let _ = getrandom::getrandom(&mut r);
    (u64::from_le_bytes(r) % n as u64) as usize
}

fn dummy(month: u32) -> String {
    let mut t = Token { month, input: [0; 32], output: [0; 64] };
    let _ = getrandom::getrandom(&mut t.input);
    let _ = getrandom::getrandom(&mut t.output);
    t.to_string()
}

// `real` in random places among BATCH entries, the rest dummies: the entries,
// and what stands at each real place
pub(crate) fn padded<T>(real: Vec<(String, T)>, month: u32) -> (Vec<String>, BTreeMap<usize, T>) {
    let mut entries: Vec<String> = (0..al::BATCH).map(|_| dummy(month)).collect();
    let mut places: Vec<usize> = (0..al::BATCH).collect();
    let mut at = BTreeMap::new();
    for (token, what) in real {
        let p = places.swap_remove(random_index(places.len()));
        entries[p] = token;
        at.insert(p, what);
    }
    (entries, at)
}

// One check signed by this box and sent through `send`: a verdict an entry
pub(crate) fn verdicts(
    kind: &al::Kind,
    t: u64,
    key: &SigningKey,
    entry: &BoxEntry,
    entries: &[String],
    send: &mut dyn FnMut(Vec<u8>) -> Result<(u16, String), String>,
) -> Result<Vec<bool>, String> {
    let sig = key.sign(&al::check_bytes(kind, &entry.key, t, entries));
    let body = json!({
        "box": { "name": entry.name, "key": hex(&entry.key), "at": entry.at, "sig": hex(&entry.sig) },
        "time": t,
        "entries": entries,
        "signature": hex(&sig.to_bytes()),
    });
    let (status, text) = send(serde_json::to_vec(&body).map_err(|e| e.to_string())?)?;
    if status != 200 {
        return Err(format!("the users Worker answered {status}: {text}"));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let verdicts: Vec<bool> = v["verdicts"].as_array().ok_or("no verdicts")?.iter().map(|b| b.as_bool().unwrap_or(false)).collect();
    if verdicts.len() != al::BATCH {
        return Err("verdicts of the wrong length".into());
    }
    Ok(verdicts)
}

// a check sent to the users Worker at `users`
pub(crate) fn post_check(kind: &al::Kind, users: &str, body: &[u8]) -> Result<(u16, String), String> {
    let mut r = agent()
        .post(&format!("{}/v1/{}/check", users.trim_end_matches('/'), kind.path))
        .header("content-type", "application/json")
        .send(body)
        .map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    let text = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
    Ok((status, text))
}

// the month's key for `kind` as the users Worker publishes it
pub(crate) fn fetch_key(kind: &al::Kind, users: &str, month: u32) -> Result<Key, String> {
    let mut r = agent()
        .get(&format!("{}/v1/{}/key?month={month}", users.trim_end_matches('/'), kind.path))
        .call()
        .map_err(|e| e.to_string())?;
    let text = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    v["key"].as_str().and_then(key_of).ok_or(format!("the users Worker gave no {} key", kind.path))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(20))).build().into()
}

impl Allowance {
    // kept in `dir` (the box's state directory)
    pub fn at(dir: &std::path::Path) -> Allowance {
        let path = dir.join(FILE);
        let state = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| State::from_json(&v))
            .unwrap_or(State { version: VERSION, ..State::default() });
        Allowance { path, state: Mutex::new(state), asked: Mutex::new(None) }
    }

    fn save(&self, s: &State) {
        let tmp = self.path.with_extension("tmp");
        let text = serde_json::to_vec(&s.to_json()).unwrap_or_default();
        if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.path)) {
            eprintln!("allowance: not kept: {e}");
        }
    }

    // Takes `tokens` for `copy`, which needs `units` a month: each a token
    // whose month counts now, never one taken here before, at least `units`
    // of them. Checked within the hour (check_due).
    pub fn take(&self, copy: Key, tokens: Vec<String>, units: u32) -> Result<(), String> {
        self.take_at(copy, tokens, units, now())
    }

    pub fn take_at(&self, copy: Key, tokens: Vec<String>, units: u32, t: u64) -> Result<(), String> {
        let mut distinct = BTreeSet::new();
        for s in &tokens {
            let tok = Token::parse(s).ok_or("a token is not well formed")?;
            if !al::accepted(tok.month, t) {
                return Err("a token's month has ended".into());
            }
            if !distinct.insert(s.clone()) {
                return Err("a token is given twice".into());
            }
        }
        if (distinct.len() as u64) < u64::from(units.max(1)) {
            return Err(format!("this copy needs {units} tokens"));
        }
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.failures >= FAILING {
            return Err("tokens cannot be checked now: no copy is taken until they can".into());
        }
        if distinct.iter().any(|x| s.held.contains(x)) {
            return Err("a token was taken here before".into());
        }
        for x in distinct {
            s.held.insert(x.clone());
            s.pending.push((copy, x, t));
        }
        self.save(&s);
        Ok(())
    }

    // the ids of a file from before copies were keyed by member, pending
    // and refused alike; none once migrated
    pub fn legacy_ids(&self) -> Vec<Key> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.version >= VERSION {
            return Vec::new();
        }
        let mut ids: BTreeSet<Key> = s.pending.iter().map(|(c, _, _)| *c).collect();
        ids.extend(s.refused.iter().copied());
        ids.into_iter().collect()
    }

    // the migration done, once: each (raw, copy) moved, and the file says so
    pub fn migrated(&self, renames: &[(Key, Key)]) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.version >= VERSION {
            return;
        }
        for (from, to) in renames {
            for (c, _, _) in s.pending.iter_mut().filter(|(c, _, _)| c == from) {
                *c = *to;
            }
            if s.refused.remove(from) {
                s.refused.insert(*to);
            }
        }
        s.version = VERSION;
        self.save(&s);
    }

    pub fn pending(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).pending.len()
    }

    // The batches due now (once an hour, whether or not any token waits, so
    // how often a box checks says nothing of what it hosts): each BATCH
    // entries, the real ones in random places among dummies, and which
    // copy each real place paid for
    fn batches(&self, t: u64) -> Vec<Batch> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if t.saturating_sub(s.last) < EVERY {
            return vec![];
        }
        let month = al::month_of(t);
        let mut out = Vec::new();
        let mut waiting = s.pending.iter();
        for i in 0..al::CHECKS_AN_HOUR as usize {
            let real: Vec<(Key, String)> = waiting.by_ref().take(al::BATCH).map(|(c, x, _)| (*c, x.clone())).collect();
            if real.is_empty() && i > 0 {
                break;
            }
            let (entries, at) = padded(real.into_iter().map(|r| (r.1.clone(), r)).collect(), month);
            out.push((entries, at));
        }
        out
    }

    // What came back for one batch: a token refused refuses its copy; every
    // real entry answered leaves the waiting list
    fn answered(&self, at: &BTreeMap<usize, (Key, String)>, verdicts: &[bool], t: u64) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        for (p, (copy, tok)) in at {
            if !verdicts.get(*p).copied().unwrap_or(false) {
                s.refused.insert(*copy);
            }
            s.pending.retain(|(c, x, _)| !(c == copy && x == tok));
        }
        s.last = t;
        s.failures = 0;
        // a token of a month that no longer counts can never come again
        s.held.retain(|x| Token::parse(x).is_some_and(|tk| al::accepted(tk.month, t)));
        self.save(&s);
    }

    // Sends the checks due to the users Worker at `users`, signed by this
    // box's network key with its boxes-list entry; how many tokens came back
    // refused. Nothing is sent before the hour is up.
    pub fn check_due(&self, users: &str, key: &SigningKey, entry: &BoxEntry) -> Result<usize, String> {
        let t = now();
        if self.key_due(t) {
            if let Err(e) = self.learn_key(users) {
                eprintln!("allowance: the month's key: {e}");
            }
        }
        self.check_with(t, key, entry, &mut |body| post_check(&al::ALLOWANCE, users, &body))
    }

    // the same, sending through `send` (tests)
    pub fn check_with(
        &self,
        t: u64,
        key: &SigningKey,
        entry: &BoxEntry,
        send: &mut dyn FnMut(Vec<u8>) -> Result<(u16, String), String>,
    ) -> Result<usize, String> {
        self.expire(t);
        let r = self.check_batches(t, key, entry, send);
        if r.is_err() {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.failures = s.failures.saturating_add(1);
            // tried again at the next hour, not at once
            s.last = t;
            self.save(&s);
        }
        r
    }

    fn check_batches(
        &self,
        t: u64,
        key: &SigningKey,
        entry: &BoxEntry,
        send: &mut dyn FnMut(Vec<u8>) -> Result<(u16, String), String>,
    ) -> Result<usize, String> {
        let mut refused = 0;
        for (entries, at) in self.batches(t) {
            let verdicts = verdicts(&al::ALLOWANCE, t, key, entry, &entries, send)?;
            refused += at.keys().filter(|p| !verdicts[**p]).count();
            self.answered(&at, &verdicts, t);
        }
        Ok(refused)
    }

    // Tokens past DEADLINE unchecked: their copies refused (fail closed)
    fn expire(&self, t: u64) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let late: Vec<(Key, String, u64)> = s.pending.iter().filter(|(_, _, at)| t.saturating_sub(*at) >= DEADLINE).cloned().collect();
        if late.is_empty() {
            return;
        }
        for (copy, tok, at) in late {
            s.pending.retain(|(c, x, a)| !(*c == copy && *x == tok && *a == at));
            if s.refused.insert(copy) {
                s.refused_on_error += 1;
            }
        }
        self.save(&s);
    }

    // copies refused because their tokens could not be checked in time
    pub fn refused_on_error(&self) -> u64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).refused_on_error
    }

    // checks failed in a row (FAILING or more: no copy is taken)
    pub fn failures(&self) -> u32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).failures
    }

    // Whether to ask for the month's key now: only while it is not known, and
    // once an hour, as this is called every few seconds and a Worker that has
    // no key to give would be asked thousands of times a day
    fn key_due(&self, t: u64) -> bool {
        if self.month_key(al::month_of(t)).is_some() {
            return false;
        }
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if asked.is_some_and(|at| t >= at && t - at < EVERY) {
            return false;
        }
        *asked = Some(t);
        true
    }

    // The month's key as the Worker gives it to this box: kept the first
    // time; another for the same month is refused and not kept (the Worker
    // showing keys of its own to some is how it would tell tokens apart)
    pub fn learn_key(&self, users: &str) -> Result<[u8; 32], String> {
        let t = now();
        let month = al::month_of(t);
        if let Some(k) = self.month_key(month) {
            return Ok(k);
        }
        let key = fetch_key(&al::ALLOWANCE, users, month)?;
        self.take_key(month, key, t)
    }

    pub fn take_key(&self, month: u32, key: [u8; 32], t: u64) -> Result<[u8; 32], String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(held) = s.keys.get(&month) {
            return if *held == key { Ok(key) } else { Err("the users Worker gave another key for this month than before".into()) };
        }
        s.keys.insert(month, key);
        // only months whose tokens still count
        s.keys.retain(|m, _| al::accepted(*m, t) || *m == al::month_of(t));
        self.save(&s);
        Ok(key)
    }

    // the month's key as this box read it, for members' devices to make
    // their tokens under
    pub fn month_key(&self, month: u32) -> Option<[u8; 32]> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).keys.get(&month).copied()
    }

    // The copies whose tokens a check refused, or that could not be
    // checked in time, handed over once
    pub fn refused_copies(&self) -> Vec<Key> {
        self.refused_copies_at(now())
    }

    pub fn refused_copies_at(&self, t: u64) -> Vec<Key> {
        self.expire(t);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let out: Vec<Key> = std::mem::take(&mut s.refused).into_iter().collect();
        if !out.is_empty() {
            self.save(&s);
        }
        out
    }
}

#[cfg(test)]
mod migrate_tests {
    use super::*;

    // a file from before copy ids: its entries move once, the file says so,
    // and a restart moves nothing again
    #[test]
    fn a_legacy_file_is_migrated_once() {
        let dir = tempfile::TempDir::new().unwrap();
        let old = json!({ "pending": [[hex(&[1; 32]), "t1", 5], [hex(&[2; 32]), "t2", 5]], "refused": [hex(&[3; 32])], "held": [], "keys": [] });
        std::fs::write(dir.path().join(FILE), old.to_string()).unwrap();
        let a = Allowance::at(dir.path());
        assert_eq!(a.legacy_ids(), vec![[1; 32], [2; 32], [3; 32]]);
        a.migrated(&[([1; 32], [11; 32]), ([3; 32], [13; 32])]);
        assert!(a.legacy_ids().is_empty());
        let s = a.state.lock().unwrap().clone();
        assert_eq!(s.pending.iter().map(|p| p.0).collect::<Vec<_>>(), vec![[11; 32], [2; 32]]);
        assert!(s.refused.contains(&[13; 32]));
        drop(s);
        // a restart: nothing moves again, whatever is asked
        let b = Allowance::at(dir.path());
        assert!(b.legacy_ids().is_empty());
        b.migrated(&[([11; 32], [99; 32])]);
        assert_eq!(b.state.lock().unwrap().pending[0].0, [11; 32]);
        // a new box's file is current from the start
        let fresh = tempfile::TempDir::new().unwrap();
        assert!(Allowance::at(fresh.path()).legacy_ids().is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [3; 32];

    fn tokens(month: u32, n: usize) -> Vec<String> {
        let p = al::blind(month, n, &mut rand_core::OsRng).unwrap();
        let (ev, proof) = al::evaluate(&al::ALLOWANCE, &SEED, month, &p.blinded, &mut rand_core::OsRng).unwrap();
        al::finish(&p, &al::month_key(&al::ALLOWANCE, &SEED, month).unwrap(), &ev, &proof).unwrap().iter().map(|t| t.to_string()).collect()
    }

    // a box's loop comes by every 30 seconds: over a day, a Worker that is
    // not set up for the allowance is asked 24 times for the key and gets 24
    // batches, whatever it answers them with; the known key is not asked for
    #[test]
    fn a_worker_without_the_allowance_is_asked_once_an_hour() {
        for (status, text) in [(503u16, "no allowance key"), (404, "not found"), (500, ""), (200, "{}")] {
            let dir = tempfile::TempDir::new().unwrap();
            let (key, entry) = (SigningKey::from_bytes(&[7; 32]), BoxEntry { name: "x".into(), key: SigningKey::from_bytes(&[7; 32]).verifying_key().to_bytes(), at: 1, sig: [0; 64] });
            let a = Allowance::at(dir.path());
            let t = now();
            let (mut keys, mut batches) = (0, 0);
            for at in (t..t + 24 * EVERY).step_by(30) {
                keys += usize::from(a.key_due(at));
                let _ = a.check_with(at, &key, &entry, &mut |_| {
                    batches += 1;
                    Ok((status, text.into()))
                });
            }
            assert_eq!((keys, batches), (24, 24), "{status}");
        }
        let dir = tempfile::TempDir::new().unwrap();
        let a = Allowance::at(dir.path());
        let t = now();
        a.take_key(al::month_of(t), al::month_key(&al::ALLOWANCE, &SEED, al::month_of(t)).unwrap(), t).unwrap();
        assert!(!a.key_due(t));
    }

    // a stand-in for the users Worker: valid under SEED and not spent before
    fn worker(spent: &mut BTreeSet<String>) -> impl FnMut(Vec<u8>) -> Result<(u16, String), String> + '_ {
        move |body| {
            let v: Value = serde_json::from_slice(&body).unwrap();
            let entries: Vec<String> = v["entries"].as_array().unwrap().iter().map(|e| e.as_str().unwrap().to_string()).collect();
            assert_eq!(entries.len(), al::BATCH);
            let verdicts: Vec<bool> = entries
                .iter()
                .map(|e| {
                    let t = Token::parse(e).unwrap();
                    al::valid(&al::ALLOWANCE, &SEED, &t) && spent.insert(e.clone())
                })
                .collect();
            Ok((200, json!({ "verdicts": verdicts }).to_string()))
        }
    }

    #[test]
    fn copies_are_taken_for_tokens_and_refused_when_spent_before() {
        let dir = tempfile::tempdir().unwrap();
        let t = 1_797_724_800; // 2026-12-20
        let month = al::month_of(t);
        let key = SigningKey::from_bytes(&[5; 32]);
        let entry = BoxEntry { name: "home1".into(), key: key.verifying_key().to_bytes(), at: 1, sig: [0; 64] };
        let a = Allowance::at(dir.path());
        let mine = tokens(month, 3);
        assert_eq!(units(500, 1 << 30), 2);
        // too few, a token twice, a malformed one, an ended month
        assert!(a.take_at([1; 32], mine[..1].to_vec(), 2, t).is_err());
        assert!(a.take_at([1; 32], vec![mine[0].clone(), mine[0].clone()], 2, t).is_err());
        assert!(a.take_at([1; 32], vec!["x".into(), mine[0].clone()], 2, t).is_err());
        assert!(a.take_at([1; 32], tokens(202610, 2), 2, t).is_err());
        a.take_at([1; 32], mine[..2].to_vec(), 2, t).unwrap();
        // never taken twice here, even for another copy
        assert!(a.take_at([2; 32], mine[1..3].to_vec(), 2, t).is_err());
        // a restart keeps what waits
        let a = Allowance::at(dir.path());
        assert_eq!(a.pending(), 2);
        // another box took the third (spent there): this one's copy goes
        let mut spent = BTreeSet::new();
        spent.insert(mine[2].clone());
        a.take_at([2; 32], vec![mine[2].clone()], 1, t).unwrap();
        let refused = a.check_with(t, &key, &entry, &mut worker(&mut spent)).unwrap();
        assert_eq!(refused, 1);
        assert_eq!(a.refused_copies(), vec![[2; 32]]);
        assert!(a.refused_copies().is_empty());
        assert_eq!(a.pending(), 0);
        // nothing more within the hour; an hour on, a batch of dummies only
        let mut calls = 0;
        a.check_with(t + 10, &key, &entry, &mut |_| { calls += 1; Ok((200, String::new())) }).unwrap();
        assert_eq!(calls, 0);
        let mut bodies = vec![];
        a.check_with(t + EVERY, &key, &entry, &mut |b| {
            bodies.push(b);
            Ok((200, json!({ "verdicts": vec![false; al::BATCH] }).to_string()))
        })
        .unwrap();
        assert_eq!(bodies.len(), 1);
        // the request says nothing of the copies
        let text = String::from_utf8(bodies[0].clone()).unwrap();
        assert!(!text.contains(&hex(&[1; 32])) && !text.contains(&hex(&[2; 32])));
    }

    // the Worker away: no token stays waiting for ever; its copy is refused
    // after DEADLINE, and while checks fail no new copy is taken
    #[test]
    fn checks_that_never_come_refuse_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let t = 1_797_724_800;
        let key = SigningKey::from_bytes(&[5; 32]);
        let entry = BoxEntry { name: "home1".into(), key: key.verifying_key().to_bytes(), at: 1, sig: [0; 64] };
        let a = Allowance::at(dir.path());
        let mine = tokens(al::month_of(t), 3);
        a.take_at([1; 32], mine[..1].to_vec(), 1, t).unwrap();
        let mut away = |_: Vec<u8>| -> Result<(u16, String), String> { Err("unreachable".into()) };
        for h in 0..FAILING as u64 {
            assert!(a.check_with(t + h * EVERY, &key, &entry, &mut away).is_err());
        }
        assert_eq!(a.failures(), FAILING);
        assert!(a.take_at([2; 32], mine[1..2].to_vec(), 1, t + 2 * EVERY).is_err(), "taken while checks fail");
        // the deadline passes: refused, counted, kept across a restart
        let a = Allowance::at(dir.path());
        assert_eq!(a.refused_copies_at(t + DEADLINE), vec![[1; 32]]);
        assert_eq!(a.refused_on_error(), 1);
        assert_eq!(a.pending(), 0);
        // a check that works again lets copies in
        a.check_with(t + DEADLINE, &key, &entry, &mut |_| Ok((200, json!({ "verdicts": vec![false; al::BATCH] }).to_string()))).unwrap();
        assert_eq!(a.failures(), 0);
        a.take_at([2; 32], mine[1..2].to_vec(), 1, t + DEADLINE).unwrap();
        // a Worker that answers 503 is a failure too
        assert!(a.check_with(t + DEADLINE + EVERY, &key, &entry, &mut |_| Ok((503, "busy".into()))).is_err());
        assert_eq!(a.failures(), 1);
    }

    // the month's key is kept as first read; another is refused
    #[test]
    fn the_months_key_is_kept_as_first_read() {
        let dir = tempfile::tempdir().unwrap();
        let t = 1_797_724_800;
        let m = al::month_of(t);
        let a = Allowance::at(dir.path());
        assert_eq!(a.take_key(m, [1; 32], t).unwrap(), [1; 32]);
        assert!(a.take_key(m, [2; 32], t).is_err());
        assert_eq!(Allowance::at(dir.path()).month_key(m), Some([1; 32]));
    }

    #[test]
    fn real_tokens_land_in_random_places() {
        let dir = tempfile::tempdir().unwrap();
        let t = 1_797_724_800;
        let a = Allowance::at(dir.path());
        let mine = tokens(al::month_of(t), 4);
        a.take_at([1; 32], mine.clone(), 4, t).unwrap();
        let mut firsts = BTreeSet::new();
        for _ in 0..20 {
            let b = a.batches(t);
            assert_eq!(b.len(), 1);
            assert_eq!(b[0].0.len(), al::BATCH);
            assert_eq!(b[0].1.len(), 4);
            firsts.insert(*b[0].1.keys().next().unwrap());
        }
        assert!(firsts.len() > 1, "real tokens always in the same place");
    }

    #[test]
    fn the_entry_is_found_in_the_list() {
        let text = json!({ "boxes": [{ "name": "home1", "key": hex(&[7; 32]), "at": 3, "sig": hex(&[1; 64]) }] }).to_string();
        let e = own_entry(&text, &[7; 32]).unwrap();
        assert_eq!((e.name.as_str(), e.at, e.sig), ("home1", 3, [1; 64]));
        assert!(own_entry(&text, &[8; 32]).is_none());
    }
}

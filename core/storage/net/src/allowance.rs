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
use crate::wire::{hex, now, Key};
use commonty_accounts_worker::allowance::{self as al, Token};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

pub const FILE: &str = "allowance.json";
// a check at most this often (seconds)
pub const EVERY: u64 = 60 * 60;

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
    // tokens waiting for a check, with the copy each paid for
    pending: Vec<(Key, String)>,
    // every token taken here whose month still counts
    held: BTreeSet<String>,
    // copies a check refused, not yet handed back
    refused: BTreeSet<Key>,
    // when a check last went out
    last: u64,
}

fn key_of(s: &str) -> Option<Key> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    Some(k)
}

impl State {
    fn to_json(&self) -> Value {
        json!({
            "pending": self.pending.iter().map(|(c, t)| json!([hex(c), t])).collect::<Vec<_>>(),
            "held": self.held,
            "refused": self.refused.iter().map(|c| hex(c)).collect::<Vec<_>>(),
            "last": self.last,
        })
    }

    fn from_json(v: &Value) -> State {
        let strs = |x: &Value| -> Vec<String> { x.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect() };
        State {
            pending: v["pending"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| Some((key_of(p[0].as_str()?)?, p[1].as_str()?.to_string())))
                .collect(),
            held: strs(&v["held"]).into_iter().collect(),
            refused: strs(&v["refused"]).iter().filter_map(|s| key_of(s)).collect(),
            last: v["last"].as_u64().unwrap_or(0),
        }
    }
}

// one check's entries, and the copy and token at each real place
type Batch = (Vec<String>, BTreeMap<usize, (Key, String)>);

pub struct Allowance {
    path: PathBuf,
    state: Mutex<State>,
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

impl Allowance {
    // kept in `dir` (the box's state directory)
    pub fn at(dir: &std::path::Path) -> Allowance {
        let path = dir.join(FILE);
        let state = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| State::from_json(&v))
            .unwrap_or_default();
        Allowance { path, state: Mutex::new(state) }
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
        if distinct.iter().any(|x| s.held.contains(x)) {
            return Err("a token was taken here before".into());
        }
        for x in distinct {
            s.held.insert(x.clone());
            s.pending.push((copy, x));
        }
        self.save(&s);
        Ok(())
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
            let real: Vec<(Key, String)> = waiting.by_ref().take(al::BATCH).cloned().collect();
            if real.is_empty() && i > 0 {
                break;
            }
            let mut entries: Vec<String> = (0..al::BATCH).map(|_| dummy(month)).collect();
            let mut places: Vec<usize> = (0..al::BATCH).collect();
            let mut at = BTreeMap::new();
            for r in real {
                let p = places.swap_remove(random_index(places.len()));
                entries[p] = r.1.clone();
                at.insert(p, r);
            }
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
            s.pending.retain(|(c, x)| !(c == copy && x == tok));
        }
        s.last = t;
        // a token of a month that no longer counts can never come again
        s.held.retain(|x| Token::parse(x).is_some_and(|tk| al::accepted(tk.month, t)));
        self.save(&s);
    }

    // Sends the checks due to the users Worker at `users`, signed by this
    // box's network key with its boxes-list entry; how many tokens came back
    // refused. Nothing is sent before the hour is up.
    pub fn check_due(&self, users: &str, key: &SigningKey, entry: &BoxEntry) -> Result<usize, String> {
        let t = now();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let url = format!("{}/v1/allowance/check", users.trim_end_matches('/'));
        self.check_with(t, key, entry, &mut |body| {
            let mut r = agent
                .post(&url)
                .header("content-type", "application/json")
                .send(body.as_slice())
                .map_err(|e| e.to_string())?;
            let status = r.status().as_u16();
            let text = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
            Ok((status, text))
        })
    }

    // the same, sending through `send` (tests)
    pub fn check_with(
        &self,
        t: u64,
        key: &SigningKey,
        entry: &BoxEntry,
        send: &mut dyn FnMut(Vec<u8>) -> Result<(u16, String), String>,
    ) -> Result<usize, String> {
        let mut refused = 0;
        for (entries, at) in self.batches(t) {
            let sig = key.sign(&al::check_bytes(&entry.key, t, &entries));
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
            refused += at.keys().filter(|p| !verdicts[**p]).count();
            self.answered(&at, &verdicts, t);
        }
        Ok(refused)
    }

    // The copies whose tokens a check refused, handed over once
    pub fn refused_copies(&self) -> Vec<Key> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let out: Vec<Key> = std::mem::take(&mut s.refused).into_iter().collect();
        if !out.is_empty() {
            self.save(&s);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [3; 32];

    fn tokens(month: u32, n: usize) -> Vec<String> {
        let p = al::blind(month, n, &mut rand_core::OsRng).unwrap();
        let (ev, proof) = al::evaluate(&SEED, month, &p.blinded, &mut rand_core::OsRng).unwrap();
        al::finish(&p, &al::month_key(&SEED, month).unwrap(), &ev, &proof).unwrap().iter().map(|t| t.to_string()).collect()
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
                    al::valid(&SEED, &t) && spent.insert(e.clone())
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

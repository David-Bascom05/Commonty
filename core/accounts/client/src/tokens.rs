// A device's blind tokens of one kind: stamps (docs/design/people.md), of
// which a device asks for a few at a time, and allowance (docs/design/addresses.md, Copies across
// homes): the account's month, asked for once in one blind batch, kept on
// the device, and handed out a few at a time with a placement of a copy on
// a box that is not the member's own.
//
// The blinds are written down before the request goes out, so an answer
// lost on the way is asked for again with the same batch: the Worker gives
// an account one month's tokens, and the same batch again gives the same
// tokens, never more.
use crate::users::{Speaker, Users};
use commonty_accounts_worker::allowance::{self as al, Kind, Pending, Token};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Default, Debug, Clone, PartialEq, Eq)]
struct Kept {
    // the batch asked for and not yet answered
    pending: Option<Pending>,
    // the month the tokens below were made for (0: none yet)
    month: u32,
    tokens: Vec<String>,
}

fn hexes(v: &[[u8; 32]]) -> Vec<String> {
    v.iter().map(hex::encode).collect()
}

fn unhexes(v: &Value) -> Option<Vec<[u8; 32]>> {
    v.as_array()?
        .iter()
        .map(|x| {
            let mut b = [0u8; 32];
            hex::decode_to_slice(x.as_str()?, &mut b).ok()?;
            Some(b)
        })
        .collect()
}

impl Kept {
    fn to_json(&self) -> Value {
        json!({
            "pending": self.pending.as_ref().map(|p| json!({
                "month": p.month,
                "inputs": hexes(&p.inputs),
                "states": p.states.iter().map(hex::encode).collect::<Vec<_>>(),
                "blinded": hexes(&p.blinded),
            })),
            "month": self.month,
            "tokens": self.tokens,
        })
    }

    fn from_json(v: &Value) -> Kept {
        let pending = (|| {
            let p = &v["pending"];
            Some(Pending {
                month: p["month"].as_u64()? as u32,
                inputs: unhexes(&p["inputs"])?,
                states: p["states"].as_array()?.iter().map(|s| hex::decode(s.as_str()?).ok()).collect::<Option<_>>()?,
                blinded: unhexes(&p["blinded"])?,
            })
        })();
        Kept {
            pending,
            month: v["month"].as_u64().unwrap_or(0) as u32,
            tokens: v["tokens"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_string)).collect(),
        }
    }
}

pub struct Wallet {
    kind: &'static Kind,
    path: PathBuf,
    kept: Mutex<Kept>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Wallet {
    // kept at `path` (beside the device's other files). The service gives a
    // month's tokens once, so a wallet that cannot be read now is an error,
    // not an empty one; a damaged one is copied beside (`.bad`)
    pub fn at(path: PathBuf, kind: &'static Kind) -> Result<Wallet, String> {
        let told = |e: std::io::Error| format!("this month's tokens cannot be read now: {e}");
        let kept = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kept::default(),
            Err(e) => return Err(told(e)),
            Ok(b) => match serde_json::from_slice::<Value>(&b).ok().filter(Value::is_object) {
                Some(v) => Kept::from_json(&v),
                None => {
                    std::fs::copy(&path, path.with_extension("bad")).map_err(told)?;
                    eprintln!("this month's tokens are damaged, kept as {}", path.with_extension("bad").display());
                    Kept::default()
                }
            },
        };
        Ok(Wallet { kind, path, kept: Mutex::new(kept) })
    }

    fn save(&self, k: &Kept) -> Result<(), String> {
        let tmp = self.path.with_extension("tmp");
        let text = serde_json::to_vec(&k.to_json()).map_err(|e| e.to_string())?;
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&text)?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.path)
        };
        write().map_err(|e| format!("tokens not kept: {e}"))
    }

    // This month's tokens, asked for when the wallet has none for it yet:
    // how many it holds afterwards. `witness`: the month's key as a box of
    // the fleet read it (Users::token_issue)
    pub fn refill(&self, users: &Users, account: &[u8; 32], by: &dyn Speaker, witness: &[u8; 32]) -> Result<usize, String> {
        self.refill_with(now(), &mut |p| users.token_issue(self.kind, account, by, p, witness))
    }

    // the same, asking through `issue` (tests)
    pub fn refill_with(&self, t: u64, issue: &mut dyn FnMut(&Pending) -> Result<Vec<Token>, String>) -> Result<usize, String> {
        let month = al::month_of(t);
        let mut k = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        // a month's one batch, or part of a month while some are left
        if k.month == month && (self.kind.batches == 1 || !k.tokens.is_empty()) {
            return Ok(k.tokens.len());
        }
        // a batch of an earlier month that was never answered is no use
        if k.pending.as_ref().is_some_and(|p| p.month != month) {
            k.pending = None;
        }
        if k.pending.is_none() {
            k.pending = Some(al::blind(month, self.kind.units as usize, &mut rand_core::OsRng)?);
            self.save(&k)?;
        }
        let pending = k.pending.clone().ok_or("no batch")?;
        let made = issue(&pending)?;
        k.pending = None;
        k.month = month;
        k.tokens = made.iter().map(Token::to_string).collect();
        self.save(&k)?;
        Ok(k.tokens.len())
    }

    // `n` tokens of this month, taken out of the wallet; fewer when it holds
    // fewer (none of an earlier month, which no box takes)
    pub fn take_tokens(&self, n: usize) -> Vec<String> {
        self.take_tokens_at(n, now())
    }

    pub fn take_tokens_at(&self, n: usize, t: u64) -> Vec<String> {
        let mut k = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if k.month != al::month_of(t) {
            if !k.tokens.is_empty() {
                k.tokens.clear();
                let _ = self.save(&k);
            }
            return vec![];
        }
        let n = n.min(k.tokens.len());
        let out: Vec<String> = k.tokens.drain(..n).collect();
        if !out.is_empty() && self.save(&k).is_err() {
            // not handed out unless the wallet no longer holds them
            k.tokens.splice(0..0, out);
            return vec![];
        }
        out
    }

    // tokens left for this month
    pub fn left(&self) -> usize {
        let k = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if k.month == al::month_of(now()) { k.tokens.len() } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [6; 32];

    fn worker(p: &Pending) -> Result<Vec<Token>, String> {
        let (ev, proof) = al::evaluate(&al::ALLOWANCE, &SEED, p.month, &p.blinded, &mut rand_core::OsRng)?;
        al::finish(p, &al::month_key(&al::ALLOWANCE, &SEED, p.month).unwrap(), &ev, &proof)
    }

    #[test]
    fn a_month_is_asked_for_once_and_a_lost_answer_asked_again_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tokens.json");
        let t = 1_797_724_800;
        let w = Wallet::at(path.clone(), &al::ALLOWANCE).unwrap();
        // the answer is lost: the batch stays written down
        assert!(w.refill_with(t, &mut |_| Err("unreachable".into())).is_err());
        let first = Wallet::at(path.clone(), &al::ALLOWANCE).unwrap().kept.lock().unwrap().pending.clone().unwrap();
        // after a restart, the same batch is asked for again
        let w = Wallet::at(path.clone(), &al::ALLOWANCE).unwrap();
        let mut asked = vec![];
        assert_eq!(w.refill_with(t, &mut |p| { asked.push(p.blinded.clone()); worker(p) }).unwrap(), al::MONTH_UNITS as usize);
        assert_eq!(asked, vec![first.blinded]);
        // nothing more asked this month
        assert_eq!(w.refill_with(t, &mut |_| panic!("asked twice")).unwrap(), 8);
        let got = w.take_tokens_at(3, t);
        assert_eq!(got.len(), 3);
        for s in &got {
            assert!(al::valid(&al::ALLOWANCE, &SEED, &Token::parse(s).unwrap()));
        }
        // handed out once: kept across a restart without them
        let w = Wallet::at(path.clone(), &al::ALLOWANCE).unwrap();
        let rest = w.take_tokens_at(10, t);
        assert_eq!(rest.len(), 5);
        assert!(got.iter().all(|g| !rest.contains(g)));
        assert!(w.take_tokens_at(1, t).is_empty());
        // next month: the old ones are worth nothing, a new batch is asked for
        let next = al::month_start(202701) + 5;
        assert!(w.take_tokens_at(1, next).is_empty());
        assert_eq!(w.refill_with(next, &mut worker).unwrap(), 8);
        assert_eq!(w.take_tokens_at(8, next).len(), 8);
    }

    // a key the Worker shows this device but not the boxes: no tokens
    #[test]
    fn a_key_the_boxes_did_not_see_makes_no_tokens() {
        use commonty_accounts_worker::service::Service;
        let mut s = Service::new([1; 32], vec![]);
        s.set_allowance(Some(SEED), None);
        let local = crate::transport::Local::new(s);
        *local.now.lock().unwrap() = 1_797_724_800;
        let users = Users::new(Box::new(local), [1; 32], vec![]);
        let month = al::month_of(1_797_724_800);
        let key = al::month_key(&al::ALLOWANCE, &SEED, month).unwrap();
        assert_eq!(users.token_key(&al::ALLOWANCE, month).unwrap(), key);
        let device = ed25519_dalek::SigningKey::from_bytes(&[2; 32]);
        let p = al::blind(month, al::MONTH_UNITS as usize, &mut rand_core::OsRng).unwrap();
        let told = al::month_key(&al::ALLOWANCE, &[7; 32], month).unwrap();
        let e = users.token_issue(&al::ALLOWANCE, &[3; 32], &device, &p, &told).unwrap_err();
        assert!(e.contains("another key for these tokens"), "{e}");
        // with the key the boxes saw it goes on to the Worker (which refuses
        // an account it does not hold, for another reason)
        let e = users.token_issue(&al::ALLOWANCE, &[3; 32], &device, &p, &key).unwrap_err();
        assert!(!e.contains("another key for these tokens"), "{e}");
    }
}

// The users Worker's MLS routes (worker/src/mls.rs), signed by this device's
// way. Nothing the Worker answers is taken on its word: packages are checked
// by the ring, bundles are MLS messages checked by every member.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use commonty_accounts::transport::Transport;
use commonty_accounts::Speaker;
use commonty_accounts_core::access::Where;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::mls::{behind_payload, place_bytes, post_payload, publish_payload, request_bytes, take_payload};
use serde_json::{json, Value};

pub struct Mls<'a> {
    pub t: &'a dyn Transport,
    pub owner: Key,
    pub account: Key,
    pub way: &'a dyn Speaker,
}

#[derive(Debug)]
pub enum Posted {
    At(u64),
    // the log has `count` entries: read them first
    Behind(u64),
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn hex32(s: &str) -> Option<Key> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    Some(k)
}

impl Mls<'_> {
    fn signed(&self, verb: &str, payload: &[u8], mut body: Value) -> Vec<u8> {
        let at = now();
        let by = self.way.public();
        let sig = self.way.sign(&request_bytes(&self.owner, verb, &self.account, &by, at, payload));
        body["account"] = json!(hex::encode(self.account));
        body["by"] = json!(hex::encode(by));
        body["at"] = json!(at);
        body["signature"] = json!(hex::encode(sig));
        body.to_string().into_bytes()
    }

    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<(u16, Value), String> {
        let a = self.t.call(method, path, body)?;
        let v: Value = serde_json::from_slice(&a.body).map_err(|_| "the users service answered something else")?;
        Ok((a.status, v))
    }

    fn ok(&self, method: &str, path: &str, body: &[u8]) -> Result<Value, String> {
        match self.call(method, path, body)? {
            (200, v) => Ok(v),
            (s, v) => Err(refused(s, &v)),
        }
    }

    // this way's packages: returns how many are kept, and whether a last resort is
    pub fn publish(&self, kps: &[Vec<u8>], last: Option<&[u8]>) -> Result<(u64, bool), String> {
        let body = json!({
            "kps": kps.iter().map(|k| B64.encode(k)).collect::<Vec<_>>(),
            "last": last.map(|l| B64.encode(l)),
        });
        let v = self.ok("POST", "/v1/mls/keypackages", &self.signed("publish", &publish_payload(kps, last), body))?;
        Ok((v["count"].as_u64().unwrap_or(0), v["last"].as_bool().unwrap_or(false)))
    }

    // one package for each way that has one, to add it to the set at `at`
    pub fn take(&self, record: &Key, at: &Where, ways: &[Key]) -> Result<Vec<(Key, Vec<u8>)>, String> {
        let mut out = Vec::new();
        let place = place_bytes(at);
        for chunk in ways.chunks(commonty_accounts_worker::mls::TAKE_MAX) {
            let body = json!({ "record": hex::encode(record), "place": hex::encode(&place),
                               "ways": chunk.iter().map(hex::encode).collect::<Vec<_>>() });
            let payload = take_payload(record, &place, chunk);
            let v = self.ok("POST", "/v1/mls/keypackages/take", &self.signed("take", &payload, body))?;
            for e in v.as_array().ok_or("the users service's packages are not a list")? {
                let (Some(w), Some(kp)) = (e["way"].as_str().and_then(hex32), e["kp"].as_str()) else {
                    continue;
                };
                if let Ok(kp) = B64.decode(kp) {
                    out.push((w, kp));
                }
            }
        }
        Ok(out)
    }

    pub fn post(&self, record: &Key, at: &Where, after: u64, bundle: &[u8]) -> Result<Posted, String> {
        let place = place_bytes(at);
        let body = json!({
            "record": hex::encode(record), "place": hex::encode(&place), "after": after,
            "bundle": B64.encode(bundle),
        });
        let body = self.signed("post", &post_payload(record, &place, after, bundle), body);
        match self.call("POST", "/v1/mls/post", &body)? {
            (200, v) => Ok(Posted::At(v["seq"].as_u64().ok_or("the users service gave no place")?)),
            (409, v) if v["count"].is_u64() => Ok(Posted::Behind(v["count"].as_u64().unwrap_or(0))),
            (s, v) => Err(refused(s, &v)),
        }
    }

    // this way is too far behind the set's group: to be removed and added
    // again by the next holder who commits
    pub fn behind(&self, record: &Key, at: &Where) -> Result<(), String> {
        let place = place_bytes(at);
        let body = json!({ "record": hex::encode(record), "place": hex::encode(&place) });
        let body = self.signed("behind", &behind_payload(record, &place), body);
        self.ok("POST", "/v1/mls/behind", &body).map(|_| ())
    }

    // a group's bundles from `from` on (one page): the log's length, the
    // first bundle it still keeps, the ways to be added again, and the page
    pub fn read(&self, group: &Key, from: u64) -> Result<Page, String> {
        let v = self.ok("GET", &format!("/v1/mls/log/{}?from={from}", hex::encode(group)), b"")?;
        let mut out = Vec::new();
        for b in v["bundles"].as_array().ok_or("the users service's log is not a list")? {
            // an entry that is not base64 is kept as nothing: members skip it
            out.push(b.as_str().and_then(|s| B64.decode(s).ok()).unwrap_or_default());
        }
        let behind = v["behind"].as_array().map_or(Vec::new(), |a| a.iter().filter_map(|w| w.as_str().and_then(hex32)).collect());
        Ok(Page {
            count: v["count"].as_u64().unwrap_or(0),
            base: v["base"].as_u64().unwrap_or(0),
            behind,
            bundles: out,
        })
    }
}

pub struct Page {
    pub count: u64,
    pub base: u64,
    pub behind: Vec<Key>,
    pub bundles: Vec<Vec<u8>>,
}

// a refusal in words, with how long it says to wait
fn refused(status: u16, v: &Value) -> String {
    let wait = v["retry_after"].as_u64().map_or_else(String::new, |s| format!("; retry after {s} s"));
    format!("the users service refused ({status}): {}{wait}", v["error"].as_str().unwrap_or(""))
}

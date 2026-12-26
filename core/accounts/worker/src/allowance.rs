// Allowance on others' boxes, paid with anonymous one-time tokens
// (docs/design/addresses.md, Copies across homes). The users Worker hands
// an account its month of tokens in one batch, blind (VOPRF, RFC 9497,
// ristretto255-SHA512): it sees blinded elements only, so a token it later
// checks cannot be tied to the account it went to. A box takes a copy of a
// member's service for tokens and has them checked for reuse in batches of
// a fixed size, padded with dummies, at most a few times an hour.
//
// What the Worker keeps: per account, the month it last issued and a digest
// of what it evaluated (so a lost answer can be asked again for the same
// tokens, never more); per month, the hashes of the tokens spent, dropped
// once the month has ended. Nothing links a token to an account, and a
// check carries no copy, service or other box.

use crate::service::{Failure, Reply, Service, Writes};
use crate::wire::{hex32, Malformed};
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_core::signin::{self, DEVICE};
use rand_core::{CryptoRng, RngCore};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use voprf::{BlindedElement, EvaluationElement, Group, Proof, Ristretto255, VoprfClient, VoprfServer};

type Suite = Ristretto255;

// one unit of allowance: a quarter core and 512 MiB, for a month
pub const UNIT_CPU: u64 = 250;
pub const UNIT_MEMORY: u64 = 512 << 20;
// an account's month: the always-on allowance (compute placement::Allowance,
// 2 cores and 4 GiB) in units
pub const MONTH_UNITS: u32 = 8;
// a check is always this many tokens, real ones padded with dummies
pub const BATCH: usize = 64;
// the storage Worker's boxes list is read again this often, and a check is
// answered only from a list at most twice that old: a box gone from the
// list is refused within the hour
pub const BOXES_EVERY: u64 = 60 * 60;
// the most checks a box may send an hour
pub const CHECKS_AN_HOUR: u32 = 4;
// a token of the month before still counts this long into a new month,
// so a copy taken in a month's last hour is checked in time
pub const GRACE: u64 = 2 * 24 * 60 * 60;
// how far a request's time may be from the Worker's
pub const SKEW: u64 = 300;

pub const ISSUE_CONTEXT: &[u8] = b"commonty allowance issue v1\0";
pub const CHECK_CONTEXT: &[u8] = b"commonty allowance check v1\0";
const KEY_INFO: &[u8] = b"commonty allowance key v1\0";

// `~ti:<account hex>`: "<month> <digest hex>", the month last issued
pub const ISSUED: &str = "~ti:";
// `~ts:<month>:<hash hex>`: a token spent; the hash is of its input alone
pub const SPENT: &str = "~ts:";

// how many units a copy of this size takes a month, at least one
pub fn units(cpu_millis: u64, memory: u64) -> u32 {
    let cpu = cpu_millis.div_ceil(UNIT_CPU);
    let mem = memory.div_ceil(UNIT_MEMORY);
    cpu.max(mem).clamp(1, u32::MAX as u64) as u32
}

// days since 1970-01-01 to (year, month), proleptic Gregorian
fn civil(days: i64) -> (i64, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m)
}

fn days_from_civil(y: i64, m: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// the month a time (seconds since 1970, UTC) falls in, as YYYYMM
pub fn month_of(t: u64) -> u32 {
    let (y, m) = civil((t / 86_400) as i64);
    (y as u32) * 100 + m
}

// when a month starts, in seconds since 1970
pub fn month_start(month: u32) -> u64 {
    (days_from_civil((month / 100) as i64, month % 100).max(0) as u64) * 86_400
}

pub fn prev_month(month: u32) -> u32 {
    if month % 100 == 1 { (month / 100 - 1) * 100 + 12 } else { month - 1 }
}

pub fn month_ok(month: u32) -> bool {
    (1..=12).contains(&(month % 100)) && (1970..=9999).contains(&(month / 100))
}

// whether a token of `month` still counts at `now`
pub fn accepted(month: u32, now: u64) -> bool {
    let current = month_of(now);
    month == current || (month == prev_month(current) && now - month_start(current) < GRACE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Token {
    pub month: u32,
    pub input: [u8; 32],
    pub output: [u8; 64],
}

impl Token {
    // "<YYYYMM>.<input hex>.<output hex>"
    pub fn parse(s: &str) -> Option<Token> {
        let mut it = s.split('.');
        let (m, i, o) = (it.next()?, it.next()?, it.next()?);
        if it.next().is_some() || m.len() != 6 || !m.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let month: u32 = m.parse().ok()?;
        if !month_ok(month) || i.bytes().chain(o.bytes()).any(|b| b.is_ascii_uppercase()) {
            return None;
        }
        let mut input = [0u8; 32];
        let mut output = [0u8; 64];
        hex::decode_to_slice(i, &mut input).ok()?;
        hex::decode_to_slice(o, &mut output).ok()?;
        Some(Token { month, input, output })
    }

    // a well-formed token no key made: padding for a check
    pub fn dummy<R: RngCore>(month: u32, rng: &mut R) -> Token {
        let mut input = [0u8; 32];
        let mut output = [0u8; 64];
        rng.fill_bytes(&mut input);
        rng.fill_bytes(&mut output);
        Token { month, input, output }
    }

    // what the spent set keeps of it
    pub fn spent_key(&self) -> String {
        let h = blake3::derive_key("commonty allowance spent v1", &self.input);
        format!("{SPENT}{}:{}", self.month, hex::encode(&h[..16]))
    }
}

impl std::fmt::Display for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.month, hex::encode(self.input), hex::encode(self.output))
    }
}

fn server(seed: &[u8; 32], month: u32) -> Option<VoprfServer<Suite>> {
    let mut info = KEY_INFO.to_vec();
    info.extend_from_slice(&month.to_be_bytes());
    VoprfServer::<Suite>::new_from_seed(seed, &info).ok()
}

// the month's public key, as published
pub fn month_key(seed: &[u8; 32], month: u32) -> Option<[u8; 32]> {
    let s = server(seed, month)?;
    Some(<Suite as Group>::serialize_elem(s.get_public_key()).into())
}

// whether the month's key made this token
pub fn valid(seed: &[u8; 32], t: &Token) -> bool {
    server(seed, t.month)
        .and_then(|s| s.evaluate(&t.input).ok())
        .is_some_and(|o| o.as_slice() == t.output)
}

// The month's batch evaluated, with its proof that the month's key did it
pub fn evaluate<R: RngCore + CryptoRng>(seed: &[u8; 32], month: u32, blinded: &[[u8; 32]], rng: &mut R) -> Result<(Vec<[u8; 32]>, Vec<u8>), String> {
    let s = server(seed, month).ok_or("no key for the month")?;
    let elems: Vec<BlindedElement<Suite>> = blinded
        .iter()
        .map(|b| BlindedElement::<Suite>::deserialize(b).map_err(|_| "a blinded element is not a point".to_string()))
        .collect::<Result<_, _>>()?;
    let r = s.batch_blind_evaluate(rng, &elems).map_err(|_| "cannot evaluate".to_string())?;
    let out = r.messages.iter().map(|m| m.serialize().into()).collect();
    Ok((out, r.proof.serialize().to_vec()))
}

// A device's request for its month, before the answer: the random inputs
// and the blinds, kept on the device until the tokens are made
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub month: u32,
    pub inputs: Vec<[u8; 32]>,
    // each VoprfClient serialized: its blind and blinded element
    pub states: Vec<Vec<u8>>,
    pub blinded: Vec<[u8; 32]>,
}

pub fn blind<R: RngCore + CryptoRng>(month: u32, n: usize, rng: &mut R) -> Result<Pending, String> {
    let mut p = Pending { month, inputs: vec![], states: vec![], blinded: vec![] };
    for _ in 0..n {
        let mut input = [0u8; 32];
        rng.fill_bytes(&mut input);
        let b = VoprfClient::<Suite>::blind(&input, rng).map_err(|_| "cannot blind".to_string())?;
        p.inputs.push(input);
        p.states.push(b.state.serialize().to_vec());
        p.blinded.push(b.message.serialize().into());
    }
    Ok(p)
}

// The tokens from the Worker's answer, only when its proof shows the
// month's published key (`key`) made every one
pub fn finish(p: &Pending, key: &[u8; 32], evaluated: &[[u8; 32]], proof: &[u8]) -> Result<Vec<Token>, String> {
    if evaluated.len() != p.inputs.len() || p.states.len() != p.inputs.len() {
        return Err("the answer has the wrong number of tokens".into());
    }
    let pk = <Suite as Group>::deserialize_elem(key).map_err(|_| "the month's key is not a point".to_string())?;
    let clients: Vec<VoprfClient<Suite>> = p
        .states
        .iter()
        .map(|s| VoprfClient::<Suite>::deserialize(s).map_err(|_| "a kept blind does not read".to_string()))
        .collect::<Result<_, _>>()?;
    let messages: Vec<EvaluationElement<Suite>> = evaluated
        .iter()
        .map(|e| EvaluationElement::<Suite>::deserialize(e).map_err(|_| "an evaluated element is not a point".to_string()))
        .collect::<Result<_, _>>()?;
    let proof = Proof::<Suite>::deserialize(proof).map_err(|_| "the proof does not read".to_string())?;
    let outs = VoprfClient::batch_finalize(&p.inputs, &clients, &messages, &proof, pk)
        .map_err(|_| "the proof does not show the month's key".to_string())?;
    let mut tokens = Vec::new();
    for (input, out) in p.inputs.iter().zip(outs) {
        let out = out.map_err(|_| "a token does not finish".to_string())?;
        let mut output = [0u8; 64];
        output.copy_from_slice(&out);
        tokens.push(Token { month: p.month, input: *input, output });
    }
    Ok(tokens)
}

fn digest(blinded: &[[u8; 32]]) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("commonty allowance batch v1");
    for b in blinded {
        h.update(b);
    }
    *h.finalize().as_bytes()
}

// what a member's device signs to ask for its month
pub fn issue_bytes(account: &[u8; 32], by: &[u8; 32], time: u64, month: u32, blinded: &[[u8; 32]]) -> Vec<u8> {
    let mut m = ISSUE_CONTEXT.to_vec();
    m.extend_from_slice(account);
    m.extend_from_slice(by);
    m.extend_from_slice(&time.to_be_bytes());
    m.extend_from_slice(&month.to_be_bytes());
    m.extend_from_slice(&digest(blinded));
    m
}

// what a box signs to have a batch checked
pub fn check_bytes(box_key: &[u8; 32], time: u64, entries: &[String]) -> Vec<u8> {
    let mut m = CHECK_CONTEXT.to_vec();
    m.extend_from_slice(box_key);
    m.extend_from_slice(&time.to_be_bytes());
    let mut h = blake3::Hasher::new_derive_key("commonty allowance check entries v1");
    for e in entries {
        h.update(&(e.len() as u64).to_be_bytes());
        h.update(e.as_bytes());
    }
    m.extend_from_slice(h.finalize().as_bytes());
    m
}

// what the storage Worker signs of each of the fleet's boxes (its boxes
// list; commonty-storage-net arbiter::box_message)
pub fn box_message(name: &str, key: &[u8; 32], at: u64) -> String {
    format!("commonty storage box v1\n{name}\n{}\n{at}", hex::encode(key))
}

// the boxes list's entries: name, key, when bound
pub type Listed = BTreeSet<(String, [u8; 32], u64)>;

// The storage Worker's boxes list (`{"boxes": [{name, key, at, sig}]}`),
// each entry checked against its key; None for text that is no list
pub fn parse_boxes(text: &str, storage_key: &[u8; 32]) -> Option<Listed> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut out = BTreeSet::new();
    for e in v["boxes"].as_array()? {
        let got = (|| {
            let name = e["name"].as_str().filter(|n| n.len() <= 64)?.to_string();
            let key = hex32(e["key"].as_str()?).ok()?;
            let at = e["at"].as_u64()?;
            let mut sig = [0u8; 64];
            hex::decode_to_slice(e["sig"].as_str()?, &mut sig).ok()?;
            crate::wire::ed_ok(storage_key, box_message(&name, &key, at).as_bytes(), &sig).then_some((name, key, at))
        })();
        out.extend(got);
    }
    Some(out)
}

// The list read over HTTP (the local service; the Worker reads it with
// its own fetch)
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch_boxes(url: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .build()
        .into();
    let mut r = agent.post(url).header("content-type", "application/json").send(b"{}".as_slice()).ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    r.body_mut().read_to_string().ok()
}

// The Worker's side: the month's seed (the secret ALLOWANCE_SEED) and the
// storage Worker's key, which vouches for boxes. Memory only besides the
// rows named above.
#[derive(Default, Debug)]
pub struct Allowance {
    pub(crate) seed: Option<[u8; 32]>,
    pub(crate) storage_key: Option<[u8; 32]>,
    // `~ti:` rows read (absent ones too)
    issued: BTreeMap<[u8; 32], Option<(u32, [u8; 32])>>,
    // `~ts:` rows read: whether each is there
    spent: BTreeMap<String, bool>,
    // where the storage Worker's boxes list is read (its base URL)
    pub(crate) storage_url: Option<String>,
    // the storage Worker's current boxes list, each entry as it signed it
    // (name, key, at), and when it was read; memory only
    boxes: Option<(u64, Listed)>,
    // checks per box key, and per box name, this hour (hour, count)
    checks: BTreeMap<[u8; 32], (u64, u32)>,
    checks_by_name: BTreeMap<String, (u64, u32)>,
    // the month the spent set was last swept in, and the listing asked for
    swept: u32,
    listed: Option<Vec<String>>,
}

impl Allowance {
    pub fn supply(&mut self, key: &str, value: Option<String>) {
        if let Some(a) = key.strip_prefix(ISSUED).and_then(|a| hex32(a).ok()) {
            let v = value.and_then(|v| {
                let (m, d) = v.split_once(' ')?;
                Some((m.parse().ok()?, hex32(d).ok()?))
            });
            self.issued.insert(a, v);
        } else if key.starts_with(SPENT) {
            self.spent.insert(key.to_string(), value.is_some());
        }
    }

    // a listing of the spent set, for the sweep
    pub fn supply_list(&mut self, prefix: &str, keys: Vec<String>) -> bool {
        if prefix != SPENT {
            return false;
        }
        self.listed = Some(keys);
        true
    }
}

#[derive(Deserialize)]
struct IssueAsk {
    account: String,
    by: String,
    time: u64,
    month: u32,
    blinded: Vec<String>,
    signature: String,
}

#[derive(Deserialize)]
struct BoxEntry {
    name: String,
    key: String,
    at: u64,
    sig: String,
}

#[derive(Deserialize)]
struct CheckAsk {
    #[serde(rename = "box")]
    by: BoxEntry,
    time: u64,
    entries: Vec<String>,
    signature: String,
}

fn sig64(s: &str) -> Result<[u8; 64], Failure> {
    let mut sig = [0u8; 64];
    hex::decode_to_slice(s, &mut sig).map_err(|_| Failure::Malformed(Malformed::Signature))?;
    Ok(sig)
}

impl Service {
    pub fn set_allowance(&mut self, seed: Option<[u8; 32]>, storage_key: Option<[u8; 32]>) {
        self.allowance.seed = seed;
        self.allowance.storage_key = storage_key;
    }

    // where the storage Worker answers (its base URL), for its boxes list
    pub fn set_allowance_storage(&mut self, url: Option<String>) {
        self.allowance.storage_url = url.filter(|u| u.starts_with("https://") || u.starts_with("http://"));
    }

    // Whether a check now needs the storage Worker's boxes list read first:
    // the URL to read it from (POST {}), when it is due
    pub fn allowance_boxes_due(&self, path: &str, now: u64) -> Option<String> {
        if path != "/v1/allowance/check" {
            return None;
        }
        let url = self.allowance.storage_url.as_ref()?;
        let fresh = self.allowance.boxes.as_ref().is_some_and(|(at, _)| now.saturating_sub(*at) < BOXES_EVERY);
        (!fresh).then(|| format!("{}/storage/boxes", url.trim_end_matches('/')))
    }

    // The boxes list as the storage Worker answered it now: only entries
    // its key signed count. A list that does not read changes nothing.
    pub fn set_allowance_boxes(&mut self, text: &str, now: u64) {
        let Some(key) = self.allowance.storage_key else { return };
        if let Some(list) = parse_boxes(text, &key) {
            self.allowance.boxes = Some((now, list));
        }
    }

    // GET /v1/allowance/key[?month=YYYYMM]: {month, key}, the month's
    // public key (this month's by default; only months whose tokens count)
    pub fn allowance_key(&self, query: Option<&str>, now: u64) -> Reply {
        let Some(seed) = self.allowance.seed else {
            return Reply::error(503, "no allowance key");
        };
        let month = query
            .unwrap_or("")
            .split('&')
            .find_map(|p| p.strip_prefix("month=").and_then(|m| m.parse::<u32>().ok()))
            .unwrap_or_else(|| month_of(now));
        if !month_ok(month) || !accepted(month, now) {
            return Reply::error(404, "no key for that month");
        }
        match month_key(&seed, month) {
            Some(k) => Reply::json(json!({ "month": month, "key": hex::encode(k) })),
            None => Reply::error(500, "no key for that month"),
        }
    }

    // POST /v1/allowance/issue {account, by, time, month, blinded, signature}:
    // {month, key, evaluated, proof}. Once an account a month; asked again
    // with the same blinded elements (a lost answer), evaluated again, which
    // makes the same tokens and no more.
    pub fn allowance_issue<R: RngCore + CryptoRng>(&mut self, body: &[u8], now: u64, rng: &mut R) -> Reply {
        self.allowance_issue_inner(body, now, rng).unwrap_or_else(|f| Reply::error(f.status(), &f.message()))
    }

    fn allowance_issue_inner<R: RngCore + CryptoRng>(&mut self, body: &[u8], now: u64, rng: &mut R) -> Result<Reply, Failure> {
        let bad = || Failure::Malformed(Malformed::Json);
        let a: IssueAsk = serde_json::from_slice(body).map_err(|_| bad())?;
        let account = hex32(&a.account).map_err(Failure::Malformed)?;
        let by = hex32(&a.by).map_err(Failure::Malformed)?;
        let sig = sig64(&a.signature)?;
        let blinded: Vec<[u8; 32]> = a.blinded.iter().map(|b| hex32(b)).collect::<Result<_, _>>().map_err(Failure::Malformed)?;
        let Some(seed) = self.allowance.seed else {
            return Ok(Reply::error(503, "no allowance key"));
        };
        if a.time.abs_diff(now) > SKEW {
            return Ok(Reply::error(400, "the device's clock is more than five minutes from the Worker's"));
        }
        if a.month != month_of(now) {
            return Ok(Reply::error(400, "tokens are given for this month only"));
        }
        if blinded.len() != MONTH_UNITS as usize {
            return Ok(Reply::error(400, "a month is a fixed number of tokens"));
        }
        if !crate::wire::ed_ok(&by, &issue_bytes(&account, &by, a.time, a.month, &blinded), &sig) {
            return Err(Failure::BadSignature);
        }
        let st = self.state();
        if !st.access(&account, Purpose::ContentWrite, now) {
            return Err(Failure::Access("not a member".into()));
        }
        let Some(i) = signin::find(&st.signin, &account) else {
            return Err(Failure::SignIn(signin::SignInRefused::NotRegistered));
        };
        if !st.signin.accounts[i].ways.iter().any(|w| w.key == by && w.kind == DEVICE) {
            return Err(Failure::SignIn(signin::SignInRefused::NotSpeaker));
        }
        self.permits(st, &account, &by, signin::Power::Use)?;
        let key = format!("{ISSUED}{}", hex::encode(account));
        let Some(held) = self.allowance.issued.get(&account).copied() else {
            let mut r = Reply::error(503, "reading");
            r.need.push(key);
            return Ok(r);
        };
        let d = digest(&blinded);
        if let Some((m, old)) = held {
            if m == a.month && old != d {
                return Ok(Reply::error(409, "this month's allowance was given already"));
            }
        }
        let (evaluated, proof) = match evaluate(&seed, a.month, &blinded, rng) {
            Ok(x) => x,
            Err(e) => return Ok(Reply::error(400, &e)),
        };
        let pk = month_key(&seed, a.month).ok_or_else(bad)?;
        self.allowance.issued.insert(account, Some((a.month, d)));
        let mut w = Writes::default();
        w.put.insert(key, format!("{} {}", a.month, hex::encode(d)));
        let mut r = Reply::json(json!({
            "month": a.month,
            "key": hex::encode(pk),
            "evaluated": evaluated.iter().map(hex::encode).collect::<Vec<_>>(),
            "proof": hex::encode(proof),
        }));
        r.writes = w;
        Ok(r)
    }

    // POST /v1/allowance/check {box: {name, key, at, sig}, time, entries,
    // signature}: {verdicts}, one per entry, true for a token the month's key
    // made that was not spent before (and now is). A box of the storage
    // Worker's signed list, by its network key; exactly BATCH entries.
    pub fn allowance_check(&mut self, body: &[u8], now: u64) -> Reply {
        self.allowance_check_inner(body, now).unwrap_or_else(|f| Reply::error(f.status(), &f.message()))
    }

    fn allowance_check_inner(&mut self, body: &[u8], now: u64) -> Result<Reply, Failure> {
        let a: CheckAsk = serde_json::from_slice(body).map_err(|_| Failure::Malformed(Malformed::Json))?;
        let (Some(seed), Some(storage)) = (self.allowance.seed, self.allowance.storage_key) else {
            return Ok(Reply::error(503, "no allowance key"));
        };
        if a.entries.len() != BATCH {
            return Ok(Reply::error(400, "a check is a fixed number of tokens"));
        }
        if a.time.abs_diff(now) > SKEW {
            return Ok(Reply::error(400, "the box's clock is more than five minutes from the Worker's"));
        }
        let box_key = hex32(&a.by.key).map_err(Failure::Malformed)?;
        let listed = sig64(&a.by.sig)?;
        let sig = sig64(&a.signature)?;
        if a.by.name.len() > 64 || !crate::wire::ed_ok(&storage, box_message(&a.by.name, &box_key, a.by.at).as_bytes(), &listed) {
            return Err(Failure::BadSignature);
        }
        // an old signature is not enough: the box must be in the list the
        // storage Worker gives now (removed boxes leave it)
        match &self.allowance.boxes {
            Some((at, list)) if now.saturating_sub(*at) < 2 * BOXES_EVERY => {
                if !list.contains(&(a.by.name.clone(), box_key, a.by.at)) {
                    return Err(Failure::Access("not a box of the storage Worker's current list".into()));
                }
            }
            _ => return Ok(Reply::error(503, "the storage Worker's boxes list is not at hand")),
        }
        if !crate::wire::ed_ok(&box_key, &check_bytes(&box_key, a.time, &a.entries), &sig) {
            return Err(Failure::BadSignature);
        }
        let tokens: Vec<Option<Token>> = a.entries.iter().map(|e| Token::parse(e)).collect();
        if tokens.iter().any(Option::is_none) {
            return Ok(Reply::error(400, "an entry is not a token"));
        }
        // what counts, and the rows it needs read first
        let live: Vec<Option<(Token, String)>> = tokens
            .into_iter()
            .flatten()
            .map(|t| (accepted(t.month, now) && valid(&seed, &t)).then(|| (t, t.spent_key())))
            .collect();
        let need: Vec<String> = live.iter().flatten().map(|(_, k)| k.clone()).filter(|k| !self.allowance.spent.contains_key(k)).collect();
        let month = month_of(now);
        let sweep = self.allowance.swept != month && self.allowance.listed.is_none();
        if !need.is_empty() || sweep {
            let mut r = Reply::error(503, "reading");
            r.need = need;
            if sweep {
                r.list = Some(SPENT.to_string());
            }
            return Ok(r);
        }
        let hour = now / 3600;
        let count = |c: Option<(u64, u32)>| match c {
            Some((h, n)) if h == hour => n,
            _ => 0,
        };
        let by_key = count(self.allowance.checks.get(&box_key).copied());
        let by_name = count(self.allowance.checks_by_name.get(&a.by.name).copied());
        if by_key >= CHECKS_AN_HOUR || by_name >= CHECKS_AN_HOUR {
            return Ok(Reply::error(429, "too many checks this hour"));
        }
        self.allowance.checks.retain(|_, (h, _)| *h == hour);
        self.allowance.checks_by_name.retain(|_, (h, _)| *h == hour);
        self.allowance.checks.insert(box_key, (hour, by_key + 1));
        self.allowance.checks_by_name.insert(a.by.name.clone(), (hour, by_name + 1));
        let mut w = Writes::default();
        let mut verdicts = Vec::with_capacity(BATCH);
        let mut seen = BTreeSet::new();
        for e in &live {
            let ok = match e {
                Some((_, k)) => !self.allowance.spent[k] && seen.insert(k.clone()),
                None => false,
            };
            if let (true, Some((_, k))) = (ok, e) {
                self.allowance.spent.insert(k.clone(), true);
                w.put.insert(k.clone(), "1".into());
            }
            verdicts.push(ok);
        }
        // the months that ended: their spent tokens count no more
        if let Some(keys) = self.allowance.listed.take() {
            let keep = prev_month(month);
            for k in keys {
                let m = k.strip_prefix(SPENT).and_then(|r| r.split(':').next()).and_then(|m| m.parse::<u32>().ok());
                if m.is_none_or(|m| m < keep) {
                    self.allowance.spent.remove(&k);
                    w.delete.push(k);
                }
            }
            self.allowance.swept = month;
        }
        let mut r = Reply::json(json!({ "verdicts": verdicts }));
        r.writes = w;
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::OsRng;

    const SEED: [u8; 32] = [9; 32];

    #[test]
    fn units_round_up_and_the_month_is_the_always_on_allowance() {
        assert_eq!(units(0, 0), 1);
        assert_eq!(units(250, 1), 1);
        assert_eq!(units(251, 0), 2);
        assert_eq!(units(100, (512 << 20) + 1), 2);
        assert_eq!(units(2000, 4 << 30), MONTH_UNITS);
    }

    #[test]
    fn months_from_times() {
        // 2026-12-20 and 2027-01-01
        assert_eq!(month_of(1_797_724_800), 202612);
        assert_eq!(month_of(1_798_761_600), 202701);
        assert_eq!(month_start(202701), 1_798_761_600);
        assert_eq!(prev_month(202701), 202612);
        assert_eq!(prev_month(202612), 202611);
        assert_eq!(month_of(0), 197001);
        assert_eq!(month_start(month_of(1_800_000_000)), 1_798_761_600);
        // a token of December counts two days into January, no longer
        let jan = month_start(202701);
        assert!(accepted(202612, jan + GRACE - 1));
        assert!(!accepted(202612, jan + GRACE));
        assert!(!accepted(202611, jan));
        assert!(!accepted(202702, jan));
    }

    #[test]
    fn tokens_are_made_blind_and_check_only_under_their_months_key() {
        let month = 202612;
        let p = blind(month, MONTH_UNITS as usize, &mut OsRng).unwrap();
        let (ev, proof) = evaluate(&SEED, month, &p.blinded, &mut OsRng).unwrap();
        let key = month_key(&SEED, month).unwrap();
        let tokens = finish(&p, &key, &ev, &proof).unwrap();
        assert_eq!(tokens.len(), 8);
        for t in &tokens {
            assert!(valid(&SEED, t));
            assert_eq!(Token::parse(&t.to_string()), Some(*t));
        }
        // the input is never what the Worker saw
        for (t, b) in tokens.iter().zip(&p.blinded) {
            assert_ne!(&t.input, b);
        }
        // another month's key, or another seed: the proof shows it
        let other = month_key(&SEED, 202701).unwrap();
        assert!(finish(&p, &other, &ev, &proof).is_err());
        let (ev2, proof2) = evaluate(&[8; 32], month, &p.blinded, &mut OsRng).unwrap();
        assert!(finish(&p, &key, &ev2, &proof2).is_err());
        // a token relabelled to another month is not valid
        let mut moved = tokens[0];
        moved.month = 202701;
        assert!(!valid(&SEED, &moved));
        assert!(!valid(&SEED, &Token::dummy(month, &mut OsRng)));
        // a dummy is well formed
        let d = Token::dummy(month, &mut OsRng).to_string();
        assert!(Token::parse(&d).is_some());
        for bad in ["202613.00.00", "2026120.aa.bb", &d.to_uppercase(), &format!("{d}.x")] {
            assert!(Token::parse(bad).is_none(), "{bad}");
        }
    }

    // one spelling only, so a token is never spent twice under two
    #[test]
    fn a_token_is_read_in_lower_case_only() {
        let lower = format!("202612.{}.{}", "ab".repeat(32), "cd".repeat(64));
        assert!(Token::parse(&lower).is_some());
        for bad in [lower.replacen("ab", "AB", 1), lower.replacen("cd", "CD", 1), lower.replacen("202612", "202613", 1)] {
            assert!(Token::parse(&bad).is_none(), "{bad}");
        }
    }
}

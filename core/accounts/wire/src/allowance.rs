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

use rand_core::{CryptoRng, RngCore};
use std::collections::BTreeSet;
use crate::wire::hex32;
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

pub fn server(seed: &[u8; 32], month: u32) -> Option<VoprfServer<Suite>> {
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

pub fn digest(blinded: &[[u8; 32]]) -> [u8; 32] {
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

//! RFC 9474 RSABSSA-SHA384-PSS-Randomized one-minute bearer credits.
//! Named mint rows never contain token serials or anonymous job keys. Spends
//! never contain account IDs. Blindness does not hide timing or collusion.
use crate::{admission::{Kind, Lifecycle}, authorization, fleet::{self, AdminCommand, Authorization, Quota}, service::{Reply, State, Writes}, wire::ed_ok};
use commonty_accounts_core::{admission::fresh, log::Key, policy::Purpose, quota as rules, signin};
use blind_rsa_signatures::{PublicKey, SecretKey, Sha384, PSS, Randomized, Signature, MessageRandomizer};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Public = PublicKey<Sha384, PSS, Randomized>;
pub use blind_rsa_signatures::{DefaultRng, BlindingResult, BlindMessage, BlindSignature, Secret as BlindSecret};
pub use blind_rsa_signatures::MessageRandomizer as Randomizer;
pub type Pair = blind_rsa_signatures::KeyPair<Sha384, PSS, Randomized>;
pub type Private = SecretKey<Sha384, PSS, Randomized>;
pub const STORED: &str = "quota:schedules";
pub const COLD: &str = "~quota:";
// Covers the worst-case JSON encoding of 1000 minute tokens plus metadata.
pub const REQUEST_MAX: usize = 2 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodKey { pub period: u64, pub public: String }
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule { pub keys: Vec<PeriodKey>, pub command: AdminCommand }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Install { pub schedule: Schedule, pub private: Vec<String> }
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Book {
    pub schedules: Vec<Schedule>,
    pub sequences: BTreeMap<String, u64>,
    #[serde(skip)] pub controller: Option<Key>,
    #[serde(skip)] request: Option<Key>,
    #[serde(skip)] rows: BTreeMap<String, Option<String>>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MintRequest {
    pub account: Key, pub by: Key, pub period: u64, pub sequence: u64,
    pub blinded: Vec<String>, pub issued_at: u64, pub expires_at: u64, pub signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct MintReply { pub request: Key, pub signatures: Vec<String> }
#[derive(Clone, Default, Serialize, Deserialize)]
struct Limit { sequence: u64, issued: u64 }
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Token { pub serial: Key, pub randomizer: Key, pub signature: String }
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redeem {
    pub subject: Key, pub enrollment_scope: Key, pub scope: Key, pub bucket: Key,
    pub period: u64, pub minutes: u64, pub targets: Vec<Key>, pub tokens: Vec<Token>,
    pub names_count: u64, pub registry_revision: u64, pub nonce: Key,
    pub issued_at: u64, pub expires_at: u64, pub signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Reservation { subject: Key, enrollment_scope: Key, period: u64, minutes: u64, token_digest: Key }
fn digest(bytes: &[u8]) -> Key { Sha256::digest(bytes).into() }
fn signed<T: Serialize>(domain: &[u8], fleet: &Key, value: &T) -> Vec<u8> {
    let mut b = domain.to_vec(); b.extend_from_slice(fleet); b.extend_from_slice(&serde_json::to_vec(value).expect("quota wire serialization")); b
}
pub fn schedule_scope(fleet: &Key, keys: &[PeriodKey]) -> Key {
    digest(&signed(b"commonty common monthly RSA quota keys v1\0", fleet, &keys))
}
pub fn mint_bytes(fleet: &Key, r: &MintRequest) -> Vec<u8> { let mut r = r.clone(); r.signature.clear(); signed(b"commonty named blind quota mint v1\0", fleet, &r) }
pub fn redeem_bytes(fleet: &Key, r: &Redeem) -> Vec<u8> { let mut r = r.clone(); r.signature.clear(); signed(b"commonty anonymous quota reservation v1\0", fleet, &r) }
pub fn token_bytes(fleet: &Key, period: u64, serial: &Key) -> Vec<u8> {
    let mut b = b"commonty one foreign runner minute v1\0".to_vec(); b.extend_from_slice(fleet); b.extend_from_slice(&period.to_be_bytes()); b.extend_from_slice(serial); b
}
pub fn public_key(encoded: &str) -> Result<Public, String> {
    if encoded.len() > 1600 { return Err("quota public key exceeds capacity".into()); }
    let der = hex::decode(encoded).map_err(|_| "invalid quota public key encoding")?;
    let key = Public::from_der(&der).map_err(|_| "invalid RSA public key")?;
    let n = key.components().n(); let e = key.components().e();
    if key.to_der().map_err(|_| "RSA encoding")? != der || n.len() != 384 || n[0] & 128 == 0 || e.iter().skip_while(|b| **b == 0).copied().collect::<Vec<_>>() != [1, 0, 1] {
        return Err("quota requires canonical RSA-3072 with exponent 65537".into());
    }
    Ok(key)
}
fn private_key(encoded: &str, public: &str) -> Result<Private, String> {
    if encoded.len() > 8192 { return Err("quota private key exceeds capacity".into()); }
    let der = hex::decode(encoded).map_err(|_| "invalid quota issuer encoding")?;
    let key = Private::from_der(&der).map_err(|_| "invalid quota issuer key")?;
    if key.to_der().map_err(|_| "issuer encoding")? != der || hex::encode(key.public_key().map_err(|_| "issuer public key")?.to_der().map_err(|_| "issuer public encoding")?) != public {
        return Err("quota issuer does not match common signed public key".into());
    }
    public_key(public)?; Ok(key)
}
fn signature(key: &Key, bytes: &[u8], encoded: &str) -> Result<(), String> {
    if encoded.len() != 128 { return Err("quota signature length".into()); }
    let sig: [u8;64] = hex::decode(encoded).map_err(|_| "quota signature encoding")?.try_into().map_err(|_| "quota signature length")?;
    if !ed_ok(key, bytes, &sig) { return Err("quota request signature invalid".into()); } Ok(())
}
impl Book {
    fn begin(&mut self, body: &[u8]) { let d = digest(body); if self.request != Some(d) { self.rows.clear(); self.request = Some(d); } }
    pub fn supply(&mut self, key: &str, value: Option<String>) { if self.rows.len() < 1100 { self.rows.insert(key.into(), value); } }
    fn need(&self, keys: &[String]) -> Vec<String> { keys.iter().filter(|k| !self.rows.contains_key(*k)).cloned().collect() }
    fn row<T: for<'a> Deserialize<'a>>(&self, key: &str) -> Result<Option<T>, String> {
        match self.rows.get(key).ok_or("quota row was not loaded")? { None => Ok(None), Some(v) => serde_json::from_str(v).map(Some).map_err(|_| "corrupt quota row".into()) }
    }
    fn put<T: Serialize>(&mut self, key: String, value: &T, writes: &mut Writes) -> Result<(), String> {
        let text = serde_json::to_string(value).map_err(|_| "quota row serialization")?;
        self.rows.insert(key.clone(), Some(text.clone())); writes.put.insert(key, text); Ok(())
    }
    pub fn key(&self, period: u64) -> Result<&PeriodKey, String> {
        self.schedules.iter().flat_map(|s| &s.keys).find(|k| k.period == period).ok_or_else(|| "monthly quota key unavailable; foreign jobs must wait".into())
    }
    pub fn install(&mut self, state: &State, count: u64, fleet: &Key, r: Install, now: u64, writes: &mut Writes) -> Result<(), String> {
        let current = rules::month(now).ok_or("invalid quota calendar")?;
        let keys = &r.schedule.keys;
        if keys.is_empty() || keys.len() > 12 || keys.len() != r.private.len() || keys.windows(2).any(|w| w[0].period >= w[1].period) || keys.iter().any(|k| k.period < current || k.period > current.saturating_add(11) || self.key(k.period).is_ok()) {
            return Err("quota schedule must add distinct immutable keys within the next twelve months".into());
        }
        if keys.iter().enumerate().any(|(i,k)| keys[..i].iter().any(|p| p.public == k.public) || self.schedules.iter().flat_map(|s| &s.keys).any(|p| p.public == k.public)) {
            return Err("each monthly quota period requires an independent RSA key".into());
        }
        let command = &r.schedule.command;
        let sequence = self.sequences.get(&hex::encode(command.account)).copied().unwrap_or(0);
        fleet::verify_admin(state, command, fleet, count, &schedule_scope(fleet, keys), now, sequence)?;
        for (key, private) in keys.iter().zip(&r.private) { private_key(private, &key.public)?; }
        for (key, private) in keys.iter().zip(&r.private) { self.put(format!("{COLD}issuer:{}", key.period), private, writes)?; }
        self.sequences.insert(hex::encode(command.account), command.sequence);
        self.schedules.push(r.schedule);
        writes.put.insert(STORED.into(), serde_json::to_string(self).map_err(|_| "quota metadata encoding")?); Ok(())
    }
    fn mint_keys(r: &MintRequest) -> Vec<String> { vec![format!("{COLD}issuer:{}", r.period), format!("{COLD}limit:{}:{}", r.period, hex::encode(r.account)), format!("{COLD}mint:{}:{}:{}", r.period, hex::encode(r.account), r.sequence)] }
    fn mint(&mut self, state: &State, fleet: &Key, r: &MintRequest, now: u64, writes: &mut Writes) -> Result<MintReply, String> {
        if r.blinded.is_empty() || r.blinded.len() > 32 || r.blinded.iter().any(|m| m.len() != 768) || rules::month(now) != Some(r.period) || !fresh(r.issued_at, r.expires_at, now, fleet::FRESH_SECONDS) { return Err("invalid or stale quota mint".into()); }
        if !state.access(&r.account, Purpose::JobSubmit, now) || !signin::speaker_ok(&state.signin, &state.names, &r.account, &r.by) || signin::may_in(&state.signin, &r.account, &[], &r.by, signin::Power::Grant).is_err() { return Err("account cannot mint job quota".into()); }
        signature(&r.by, &mint_bytes(fleet, r), &r.signature)?;
        // Retry identity excludes the short-lived transport timestamp/signature.
        let identity = digest(&signed(b"commonty blind mint identity v1\0", fleet, &(r.account, r.period, r.sequence, &r.blinded)));
        let keys = Self::mint_keys(r);
        if let Some(old) = self.row::<MintReply>(&keys[2])? { return if old.request == identity { Ok(old) } else { Err("mint sequence already used by another request".into()) }; }
        let old = self.row::<Limit>(&keys[1])?.unwrap_or_default();
        let next = rules::mint(rules::Mint { sequence: old.sequence, issued: old.issued }, r.sequence, r.blinded.len() as u64).map_err(|e| format!("quota mint refused: {e:?}"))?;
        let issuer: String = self.row(&keys[0])?.ok_or("quota issuer key unavailable")?;
        let key = private_key(&issuer, &self.key(r.period)?.public)?;
        let mut signatures = Vec::new();
        for encoded in &r.blinded {
            let bytes = hex::decode(encoded).map_err(|_| "invalid blind message")?;
            signatures.push(hex::encode(key.blind_sign(&bytes).map_err(|_| "blind signing failed")?.0));
        }
        let answer = MintReply { request: identity, signatures };
        self.put(keys[1].clone(), &Limit { sequence: next.sequence, issued: next.issued }, writes)?;
        self.put(keys[2].clone(), &answer, writes)?; Ok(answer)
    }
}
impl Book {
    fn redeem_keys(r: &Redeem) -> Vec<String> {
        let mut keys = vec![format!("{COLD}reservation:{}", hex::encode(r.bucket))];
        keys.extend(r.tokens.iter().map(|t| format!("{COLD}spent:{}:{}", r.period, hex::encode(t.serial)))); keys
    }
    fn redeem(&mut self, registry: &crate::admission::Book, fleet: &Key, r: &Redeem, signer: &SigningKey, now: u64, writes: &mut Writes) -> Result<Authorization, String> {
        if r.names_count != registry.names_count || r.registry_revision != registry.revision || !fresh(r.issued_at, r.expires_at, now, fleet::FRESH_SECONDS) ||
            r.minutes == 0 || r.minutes > rules::MONTHLY_MINUTES || r.targets.is_empty() || r.targets.len() > 32 || r.targets.windows(2).any(|w| w[0] >= w[1]) || r.tokens.len() > 1000 {
            return Err("quota reservation snapshot, runtime or targets invalid".into());
        }
        let job = registry.records.get(&hex::encode(r.subject)).ok_or("job is not enrolled")?;
        if job.kind != Kind::Job || job.lifecycle != Lifecycle::Active || job.scope != r.enrollment_scope { return Err("quota job is revoked or enrollment scope differs".into()); }
        signature(&job.key, &redeem_bytes(fleet, r), &r.signature)?;
        let mut targets = Vec::new();
        for key in &r.targets {
            let record = registry.records.get(&hex::encode(key)).ok_or("quota target is not enrolled")?;
            if record.kind != Kind::Box || record.lifecycle != Lifecycle::Active { return Err("quota target unavailable".into()); }
            targets.push(authorization::target(record));
        }
        let keys = Self::redeem_keys(r);
        let token_digest = digest(&signed(b"commonty reservation tokens v1\0", fleet, &r.tokens));
        match self.row::<Reservation>(&keys[0])? {
            Some(old) => {
                if old.subject != r.subject || old.enrollment_scope != r.enrollment_scope || old.period != r.period || old.minutes != r.minutes || (!r.tokens.is_empty() && old.token_digest != token_digest) {
                    return Err("quota reservation already belongs to another job or token set".into());
                }
            }
            None => {
                if rules::month(now) != Some(r.period) || r.tokens.len() as u64 != r.minutes || r.tokens.windows(2).any(|w| w[0].serial >= w[1].serial) { return Err("new reservation requires current-month sorted distinct minute tokens".into()); }
                let public = public_key(&self.key(r.period)?.public)?;
                for (token, key) in r.tokens.iter().zip(&keys[1..]) {
                    if self.row::<Key>(key)?.is_some() { return Err("quota token already spent".into()); }
                    if token.signature.len() != 768 { return Err("quota token signature length".into()); }
                    let sig = Signature(hex::decode(&token.signature).map_err(|_| "quota token encoding")?);
                    public.verify(&sig, Some(MessageRandomizer(token.randomizer)), token_bytes(fleet, r.period, &token.serial)).map_err(|_| "quota token invalid for fleet or month")?;
                }
                // All proofs and uniqueness checks succeeded before any write.
                for key in &keys[1..] { self.put(key.clone(), &r.bucket, writes)?; }
                self.put(keys[0].clone(), &Reservation { subject: r.subject, enrollment_scope: r.enrollment_scope, period: r.period, minutes: r.minutes, token_digest }, writes)?;
            }
        }
        let mut answer = Authorization { fleet: *fleet, subject: r.subject, scope: r.scope, targets, policy_revision: registry.revision,
            issued_at: now, expires_at: r.expires_at, nonce: r.nonce,
            quota: Some(Quota { bucket: r.bucket, period: r.period, limit_minutes: r.minutes, reserved_minutes: r.minutes, owner_only: false }), signature: String::new() };
        answer.signature = hex::encode(signer.sign(&fleet::authorization_bytes(&answer)).to_bytes()); Ok(answer)
    }
}
impl crate::service::Service {
    pub fn set_quota_controller(&mut self, key: Key) { self.quota.controller = Some(key); }
    pub fn quota_route(&mut self, route: &str, body: &[u8], now: u64) -> Result<Reply, String> {
        if body.len() > REQUEST_MAX { return Err("quota request exceeds capacity".into()); }
        let mut book = self.quota.clone(); book.begin(body);
        let mut writes = Writes::default();
        let owner = self.owner();
        let result = match route {
            "keys" => serde_json::json!({ "schedules": book.schedules, "names_count": self.len(), "period": rules::month(now), "next_sequence": book.sequences }),
            "install" => {
                let request: Install = serde_json::from_slice(body).map_err(|_| "invalid quota schedule")?;
                self.permits(self.state(), &request.schedule.command.account, &request.schedule.command.by, signin::Power::Grant).map_err(|e| e.message())?;
                book.install(self.state(), self.len(), &owner, request, now, &mut writes)?;
                serde_json::json!({ "installed": true })
            }
            "status" => {
                let request: MintRequest = serde_json::from_slice(body).map_err(|_| "invalid quota status")?;
                if request.sequence != 0 || !request.blinded.is_empty() || rules::month(now) != Some(request.period) || !fresh(request.issued_at, request.expires_at, now, fleet::FRESH_SECONDS) { return Err("invalid quota status challenge".into()); }
                self.permits(self.state(), &request.account, &request.by, signin::Power::Grant).map_err(|e| e.message())?;
                if !self.state().access(&request.account, Purpose::JobSubmit, now) || !signin::speaker_ok(&self.state().signin, &self.state().names, &request.account, &request.by) { return Err("account cannot request job quota".into()); }
                signature(&request.by, &mint_bytes(&owner, &request), &request.signature)?;
                let key = Book::mint_keys(&request)[1].clone(); let need = book.need(std::slice::from_ref(&key));
                if !need.is_empty() { self.quota = book; return Ok(Reply {need,..Reply::json(serde_json::Value::Null)}); }
                serde_json::to_value(book.row::<Limit>(&key)?.unwrap_or_default()).map_err(|_| "quota status encoding")?
            }
            "mint" => {
                let request: MintRequest = serde_json::from_slice(body).map_err(|_| "invalid quota mint")?;
                if request.blinded.len() > 32 { return Err("quota mint batch exceeds capacity".into()); }
                self.permits(self.state(), &request.account, &request.by, signin::Power::Grant).map_err(|e| e.message())?;
                let need = book.need(&Book::mint_keys(&request));
                if !need.is_empty() { self.quota = book; return Ok(Reply { need, ..Reply::json(serde_json::Value::Null) }); }
                serde_json::to_value(book.mint(self.state(), &owner, &request, now, &mut writes)?).map_err(|_| "quota answer encoding")?
            }
            "refund" => {
                let request: Refund = serde_json::from_slice(body).map_err(|_| "invalid quota refund")?;
                if request.blinded.len() > 32 || request.checkpoint.hold.len() > 128 { return Err("quota refund exceeds capacity".into()); }
                let need = book.need(&Book::refund_keys(&owner, &request));
                if !need.is_empty() { self.quota = book; return Ok(Reply { need, ..Reply::json(serde_json::Value::Null) }); }
                serde_json::to_value(book.refund(&self.fleet, &owner, &request, now, &mut writes)?).map_err(|_| "refund answer encoding")?
            }
            "redeem" => {
                let request: Redeem = serde_json::from_slice(body).map_err(|_| "invalid quota spend")?;
                if request.tokens.len() > 1000 { return Err("quota token batch exceeds capacity".into()); }
                let need = book.need(&Book::redeem_keys(&request));
                if !need.is_empty() { self.quota = book; return Ok(Reply { need, ..Reply::json(serde_json::Value::Null) }); }
                let signer = self.access.attester.clone().ok_or("quota attester unavailable")?;
                let mut registry = self.fleet.clone(); registry.observe_names(self.len())?;
                let result = book.redeem(&registry, &owner, &request, &signer, now, &mut writes)?;
                serde_json::to_value(result).map_err(|_| "quota answer encoding")?
            }
            _ => return Err("unknown quota operation".into()),
        };
        self.quota = book; Ok(Reply { writes, ..Reply::json(result) })
    }
}
/// Wire-compatible with the controller's durable immutable final hold record.
/// The signing key is pinned deployment configuration, never requester input.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finalized {
    pub fleet: String, pub hold: String, pub subject: String, pub bucket: String,
    pub period: u64, pub reserved_minutes: u64, pub charged_minutes: u64,
    pub revision: u64, pub signature: String,
}
impl Finalized {
    pub fn bytes(&self) -> Vec<u8> {
        let mut c = self.clone(); c.signature.clear();
        let mut b = b"commonty controller finalized quota hold v1\0".to_vec();
        b.extend_from_slice(&serde_json::to_vec(&c).expect("final quota serialization")); b
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refund {
    pub checkpoint: Finalized, pub sequence: u64, pub blinded: Vec<String>,
    pub issued_at: u64, pub expires_at: u64, pub signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct RefundCredit { checkpoint: Key, subject: Key, period: u64, remaining: u64, sequence: u64 }
pub fn refund_bytes(fleet: &Key, r: &Refund) -> Vec<u8> { let mut r = r.clone(); r.signature.clear(); signed(b"commonty blind unused quota refund v1\0", fleet, &r) }
impl Book {
    fn refund_keys(fleet: &Key, r: &Refund) -> Vec<String> {
        // Deduplicate fleet+hold forever, independently of mutable signatures,
        // revision strings or how many times a checkpoint is presented.
        let id = hex::encode(digest(&signed(b"commonty final quota hold identity v1\0", fleet, &r.checkpoint.hold)));
        vec![format!("{COLD}refund:{id}"), format!("{COLD}refund-batch:{id}:{}", r.sequence), format!("{COLD}issuer:{}", r.checkpoint.period), format!("{COLD}reservation:{}", r.checkpoint.bucket)]
    }
    fn refund(&mut self, registry: &crate::admission::Book, fleet: &Key, r: &Refund, now: u64, writes: &mut Writes) -> Result<MintReply, String> {
        let c = &r.checkpoint;
        if c.fleet != hex::encode(fleet) || c.hold.is_empty() || c.hold.len() > 128 || c.bucket.len() != 64 || c.revision == 0 ||
            r.blinded.is_empty() || r.blinded.len() > 32 || r.blinded.iter().any(|b| b.len() != 768) || !fresh(r.issued_at, r.expires_at, now, fleet::FRESH_SECONDS) || rules::month(now) != Some(c.period) {
            return Err("invalid refund or its monthly credits have expired".into());
        }
        let controller = self.controller.ok_or("controller quota verification key is not configured")?;
        signature(&controller, &c.bytes(), &c.signature)?;
        let subject: Key = hex::decode(&c.subject).map_err(|_| "refund subject encoding")?.try_into().map_err(|_| "refund subject length")?;
        let job = registry.records.get(&c.subject).ok_or("refund job is not enrolled")?;
        if job.key != subject || job.kind != Kind::Job || job.lifecycle != Lifecycle::Active { return Err("refund job is revoked".into()); }
        signature(&subject, &refund_bytes(fleet, r), &r.signature)?;
        let keys = Self::refund_keys(fleet, r);
        let reserved: Reservation = self.row(&keys[3])?.ok_or("refund reservation does not exist")?;
        if reserved.subject != subject || reserved.period != c.period || reserved.minutes != c.reserved_minutes { return Err("checkpoint differs from authority reservation".into()); }
        let amount = rules::refund(c.reserved_minutes, c.charged_minutes, false).map_err(|_| "invalid controller charge")?;
        let checkpoint = digest(&c.bytes());
        let mut credit = self.row::<RefundCredit>(&keys[0])?.unwrap_or(RefundCredit { checkpoint, subject, period: c.period, remaining: amount, sequence: 0 });
        if credit.checkpoint != checkpoint || credit.subject != subject || credit.period != c.period { return Err("hold already finalized by another checkpoint".into()); }
        let identity = digest(&signed(b"commonty blind refund batch identity v1\0", fleet, &(checkpoint, r.sequence, &r.blinded)));
        if let Some(old) = self.row::<MintReply>(&keys[1])? { return if old.request == identity { Ok(old) } else { Err("refund sequence already used".into()) }; }
        if credit.sequence.checked_add(1) != Some(r.sequence) || r.blinded.len() as u64 > credit.remaining { return Err("refund exhausted or sequence differs".into()); }
        let issuer: String = self.row(&keys[2])?.ok_or("quota issuer unavailable")?;
        let key = private_key(&issuer, &self.key(c.period)?.public)?;
        let mut signatures = Vec::new();
        for blinded in &r.blinded { signatures.push(hex::encode(key.blind_sign(hex::decode(blinded).map_err(|_| "refund blinded message encoding")?).map_err(|_| "refund blind signing failed")?.0)); }
        credit.remaining -= r.blinded.len() as u64; credit.sequence = r.sequence;
        let answer = MintReply { request: identity, signatures };
        self.put(keys[0].clone(), &credit, writes)?; self.put(keys[1].clone(), &answer, writes)?; Ok(answer)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use blind_rsa_signatures::{KeyPair, DefaultRng, BlindSignature};
    use crate::admission::{Owned, Book as Registry};
    fn key(n: u8) -> SigningKey { SigningKey::from_bytes(&[n;32]) }
    fn state(fleet: Key, account: Key) -> State {
        let mut s = State::new(fleet);
        s.names.accounts.push(commonty_accounts_core::log::Account { key: account, kind: commonty_accounts_core::log::Kind::Person,
            name: commonty_accounts_core::username::Name::stored(b"member").unwrap(), old: vec![], admin: true, renamed_at: 0, seen: 0 }); s
    }
    fn load(book: &mut Book, keys: Vec<String>, disk: &BTreeMap<String,String>) { for key in keys { book.supply(&key, disk.get(&key).cloned()); } }
    fn commit(w: &mut Writes, disk: &mut BTreeMap<String,String>) { disk.append(&mut w.put); for k in w.delete.drain(..) { disk.remove(&k); } }
    fn signed_mint(mut r: MintRequest, fleet: &Key) -> MintRequest { r.signature = hex::encode(key(1).sign(&mint_bytes(fleet,&r)).to_bytes()); r }
    fn signed_spend(mut r: Redeem, fleet: &Key) -> Redeem { r.signature = hex::encode(key(2).sign(&redeem_bytes(fleet,&r)).to_bytes()); r }
    fn signed_refund(mut r: Refund, fleet: &Key) -> Refund { r.signature = hex::encode(key(2).sign(&refund_bytes(fleet,&r)).to_bytes()); r }
    // These are already-admitted registry fixtures. Ownership proof verification
    // is covered separately; quota must not reinterpret an untrusted proof.
    fn enrolled(n: u8, kind: Kind) -> Owned {
        let k = key(n).verifying_key().to_bytes();
        Owned { key:k,kind,lifecycle:Lifecycle::Active,revision:1,context:crate::ownership::Context {
            fleet:[9;32],roster_revision:1,admin_epoch:1,box_key:k,box_revision:0,purpose:[0;32],nonce:[0;32],expires_at:1 },
            ciphertext:crate::ownership::Ciphertext {c1:[0;32],c2:[0;32]},proof_digest:[n;32],signature:String::new(),scope:[5;32] }
    }
    #[test]
    fn blind_mint_retry_spend_refund_and_restart_never_duplicate_credit() {
        let now = 1735689600; let period = rules::month(now).unwrap(); let fleet = [9;32];
        let account = key(1).verifying_key().to_bytes(); let mut state = state(fleet, account);
        let kp = KeyPair::<Sha384,PSS,Randomized>::generate(&mut DefaultRng,3072).unwrap();
        let public = hex::encode(kp.pk.to_der().unwrap()); public_key(&public).unwrap();
        assert!(public_key(&format!("00{public}")).is_err());
        let keys = vec![PeriodKey { period, public:public.clone() }];
        let mut command = AdminCommand {fleet,account,by:account,names_count:1,sequence:1,issued_at:now,expires_at:now+30,scope:schedule_scope(&fleet,&keys),signature:String::new()};
        command.signature = hex::encode(key(1).sign(&fleet::admin_bytes(&command)).to_bytes());
        let mut book = Book::default(); let mut disk = BTreeMap::new(); let mut w = Writes::default();
        book.install(&state,1,&fleet,Install {schedule:Schedule {keys,command},private:vec![hex::encode(kp.sk.to_der().unwrap())]},now,&mut w).unwrap();
        commit(&mut w,&mut disk);
        let message = token_bytes(&fleet,period,&[7;32]); let blinding = kp.pk.blind(&mut DefaultRng,&message).unwrap();
        let r = signed_mint(MintRequest {account,by:account,period,sequence:1,blinded:vec![hex::encode(&blinding.blind_message.0)],issued_at:now,expires_at:now+30,signature:String::new()},&fleet);
        load(&mut book,Book::mint_keys(&r),&disk);
        let issued = book.mint(&state,&fleet,&r,now,&mut w).unwrap(); commit(&mut w,&mut disk);
        let sig = kp.pk.finalize(&BlindSignature(hex::decode(&issued.signatures[0]).unwrap()),&blinding,&message).unwrap();
        let token = Token {serial:[7;32],randomizer:blinding.msg_randomizer.unwrap().0,signature:hex::encode(sig.0)};
        // Lost response, process restart, identical retry: no new charge/signature.
        book = serde_json::from_str(&disk[STORED]).unwrap(); load(&mut book,Book::mint_keys(&r),&disk);
        assert_eq!(book.mint(&state,&fleet,&r,now,&mut w).unwrap().signatures,issued.signatures); assert!(w.put.is_empty());
        let mut conflicting = r.clone(); conflicting.blinded[0] = "00".repeat(384); conflicting = signed_mint(conflicting,&fleet);
        assert!(book.mint(&state,&fleet,&conflicting,now,&mut w).is_err()); assert!(w.put.is_empty());
        let mut next = r.clone(); next.sequence=2; next=signed_mint(next,&fleet); load(&mut book,Book::mint_keys(&next),&disk);
        book.rows.insert(Book::mint_keys(&next)[1].clone(),Some(serde_json::to_string(&Limit {sequence:1,issued:1000}).unwrap()));
        assert!(book.mint(&state,&fleet,&next,now,&mut w).is_err()); assert!(w.put.is_empty());
        state.policies.push(commonty_accounts_core::policy::Policy {account,revision:1,status:commonty_accounts_core::policy::Status::Export {since:now,deadline:now+2592000}});
        assert!(book.mint(&state,&fleet,&r,now,&mut w).is_err());
        let mut registry = Registry {revision:1,names_count:1,..Default::default()};
        for item in [enrolled(2,Kind::Job),enrolled(3,Kind::Box)] {registry.records.insert(hex::encode(item.key),item);}
        let r = signed_spend(Redeem {subject:key(2).verifying_key().to_bytes(),enrollment_scope:[5;32],scope:[6;32],bucket:[8;32],period,minutes:1,
            targets:vec![key(3).verifying_key().to_bytes()],tokens:vec![token],names_count:1,registry_revision:1,nonce:[4;32],issued_at:now,expires_at:now+30,signature:String::new()},&fleet);
        load(&mut book,Book::redeem_keys(&r),&disk);
        let receipt = book.redeem(&registry,&fleet,&r,&key(4),now,&mut w).unwrap(); assert!(!receipt.quota.unwrap().owner_only); commit(&mut w,&mut disk);
        let mut repeated=r.clone(); repeated.bucket=[10;32]; repeated=signed_spend(repeated,&fleet); load(&mut book,Book::redeem_keys(&repeated),&disk);
        assert!(book.redeem(&registry,&fleet,&repeated,&key(4),now,&mut w).is_err()); assert!(w.put.is_empty());
        let mut refresh=r.clone(); refresh.tokens.clear();refresh.scope=[11;32];refresh.nonce=[12;32];refresh=signed_spend(refresh,&fleet);
        load(&mut book,Book::redeem_keys(&refresh),&disk);
        assert_eq!(book.redeem(&registry,&fleet,&refresh,&key(4),now,&mut w).unwrap().scope,[11;32]); assert!(w.put.is_empty());
        let mut wrong=r.clone();wrong.period+=1;wrong.bucket=[13;32];wrong=signed_spend(wrong,&fleet);load(&mut book,Book::redeem_keys(&wrong),&disk);
        assert!(book.redeem(&registry,&fleet,&wrong,&key(4),now,&mut w).is_err());
        let mut finality=Finalized {fleet:hex::encode(fleet),hold:format!("{}/1",hex::encode(r.subject)),subject:hex::encode(r.subject),bucket:hex::encode(r.bucket),period,reserved_minutes:1,charged_minutes:0,revision:1,signature:String::new()};
        finality.signature=hex::encode(key(5).sign(&finality.bytes()).to_bytes()); book.controller=Some(key(5).verifying_key().to_bytes());
        let refund_blinding=kp.pk.blind(&mut DefaultRng,token_bytes(&fleet,period,&[14;32])).unwrap();
        let refund=signed_refund(Refund {checkpoint:finality,sequence:1,blinded:vec![hex::encode(&refund_blinding.blind_message.0)],issued_at:now,expires_at:now+30,signature:String::new()},&fleet);
        load(&mut book,Book::refund_keys(&fleet,&refund),&disk);
        let returned=book.refund(&registry,&fleet,&refund,now,&mut w).unwrap(); commit(&mut w,&mut disk);
        kp.pk.finalize(&BlindSignature(hex::decode(&returned.signatures[0]).unwrap()),&refund_blinding,token_bytes(&fleet,period,&[14;32])).unwrap();
        book=serde_json::from_str(&disk[STORED]).unwrap();book.controller=Some(key(5).verifying_key().to_bytes());load(&mut book,Book::refund_keys(&fleet,&refund),&disk);
        assert_eq!(book.refund(&registry,&fleet,&refund,now,&mut w).unwrap().signatures,returned.signatures);assert!(w.put.is_empty());
        let mut again=refund.clone();again.sequence=2;again=signed_refund(again,&fleet);load(&mut book,Book::refund_keys(&fleet,&again),&disk);
        assert!(book.refund(&registry,&fleet,&again,now,&mut w).is_err());assert!(w.put.is_empty());
        let mut forged=refund.clone();forged.checkpoint.revision+=1;forged.checkpoint.signature=hex::encode(key(5).sign(&forged.checkpoint.bytes()).to_bytes());forged=signed_refund(forged,&fleet);
        assert!(book.refund(&registry,&fleet,&forged,now,&mut w).is_err());
        registry.records.get_mut(&hex::encode(r.subject)).unwrap().lifecycle=Lifecycle::Revoked;
        assert!(book.redeem(&registry,&fleet,&refresh,&key(4),now,&mut w).is_err());
        assert!(book.refund(&registry,&fleet,&refund,now,&mut w).is_err());
    }
}

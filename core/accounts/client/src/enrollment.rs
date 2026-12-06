//! Anonymous enrollment and lifecycle client. The installed app supplies its
//! embedded Tor transport; named Users calls never carry these submissions.
use crate::{fleet::{verify_epoch, DevicePrivacy}, transport::Transport, Speaker};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::{admission::{self, Action, Challenge, Epoch, Operation, Owned, Submission}, fleet::{AuthorityCache, Checkpoint}, ownership::{self, Secret}, service::{State, PAGE}, wire::{ed_ok, Record}};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::json;
use zeroize::Zeroizing;

pub struct Enrollment {
    transport: Box<dyn Transport>, fleet: Key, admins: Vec<String>, names_key: Key,
    pin: (u64, Key),
}
pub struct Snapshot { pub state: State, pub records: Vec<Record>, pub checkpoint: Checkpoint }
pub struct Prepared { pub submission: Submission, opening: Secret, pub epoch: Epoch }
impl Prepared {
    pub fn attach_box_signature(&mut self, signature: &str) -> Result<(), String> {
        let bytes = B64.decode(&self.submission.proof).map_err(|_| "prepared proof encoding")?;
        let sig: [u8; 64] = hex::decode(signature).map_err(|_| "box signature encoding")?.try_into().map_err(|_| "box signature length")?;
        if !ed_ok(&self.submission.action.subject, &admission::participation_bytes(&self.submission.challenge.context, &bytes), &sig) { return Err("pairing box did not sign this exact enrollment".into()); }
        self.submission.signature = signature.into(); Ok(())
    }
    /// Seal these bytes to protected client storage BEFORE submission. They
    /// allow owner lifecycle actions without contacting/cooperating with a box.
    pub fn protected_bytes(&self) -> Result<Zeroizing<Vec<u8>>, String> {
        #[derive(Serialize)] struct Saved<'a> { submission: &'a Submission, opening: Key, epoch: &'a Epoch }
        let mut saved = Saved { submission: &self.submission, opening: self.opening.bytes(), epoch: &self.epoch };
        let result = serde_json::to_vec(&saved).map(Zeroizing::new).map_err(|e| e.to_string());
        zeroize::Zeroize::zeroize(&mut saved.opening); result
    }
    pub fn from_protected(bytes: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)] struct Saved { submission: Submission, opening: Key, epoch: Epoch }
        let mut saved: Saved = serde_json::from_slice(bytes).map_err(|_| "invalid sealed owner record")?;
        let opening = Secret::from_bytes(saved.opening).map_err(|_| "invalid owner opening");
        zeroize::Zeroize::zeroize(&mut saved.opening);
        Ok(Self { submission: saved.submission, opening: opening?, epoch: saved.epoch })
    }
    pub fn opening(&self) -> &Secret { &self.opening }
}

fn now() -> Result<u64, String> { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).map_err(|_| "clock predates epoch".into()) }
impl Enrollment {
    pub fn new(transport: Box<dyn Transport>, fleet: Key, admins: Vec<String>, names_key: Key, pin: (u64, Key)) -> Self { Self { transport, fleet, admins, names_key, pin } }
    pub fn pin(&self) -> (u64, Key) { self.pin }
    pub fn pair(&self, endpoint: &str, request: &serde_json::Value) -> Result<String, String> {
        let bytes = serde_json::to_vec(request).map_err(|e| e.to_string())?;
        let response = self.transport.pairing(endpoint, &bytes)?;
        if response.status != 200 { return Err(format!("box pairing refused ({})", response.status)); }
        #[derive(Deserialize)] struct Paired { signature: String }
        let paired: Paired = serde_json::from_slice(&response.body).map_err(|_| "invalid box pairing response")?;
        Ok(paired.signature)
    }
    fn call<T: serde::de::DeserializeOwned>(&self, method: &str, path: &str, value: serde_json::Value) -> Result<T, String> {
        let body = if method == "GET" { Vec::new() } else { serde_json::to_vec(&value).map_err(|e| e.to_string())? };
        let r = self.transport.call(method, path, &body)?;
        if r.status != 200 { return Err(format!("anonymous authority refused ({}): {}", r.status, String::from_utf8_lossy(&r.body))); }
        serde_json::from_slice(&r.body).map_err(|_| "invalid anonymous authority answer".into())
    }
    /// Fetch identical public pages from zero, never a named client's unique
    /// saved suffix. A fresh checkpoint binds every checked entry and old pin.
    pub fn snapshot(&mut self) -> Result<Snapshot, String> { self.snapshot_with_clock(now) }
    pub fn snapshot_at(&mut self, clock: u64) -> Result<Snapshot, String> { self.snapshot_with_clock(|| Ok(clock)) }
    fn snapshot_with_clock(&mut self, clock: impl Fn() -> Result<u64, String>) -> Result<Snapshot, String> {
        let mut cache = AuthorityCache::new(self.fleet, self.admins.clone(), self.names_key); cache.pin(self.pin.0, self.pin.1)?;
        let mut records = Vec::new();
        loop {
            #[derive(Deserialize)] struct Page { entries: Vec<Record>, count: u64 }
            let page: Page = self.call("GET", &format!("/v1/log?from={}&limit={PAGE}", records.len()), json!(null))?;
            if page.count < cache.count() || page.entries.len() > PAGE as usize || (page.entries.is_empty() && page.count != cache.count()) { return Err("anonymous accounts log is incomplete".into()); }
            cache.append(&page.entries)?; records.extend(page.entries);
            if cache.count() == page.count { break; }
            if cache.count() > page.count { return Err("anonymous accounts log count differs".into()); }
        }
        let mut nonce = [0; 32]; OsRng.fill_bytes(&mut nonce);
        let checkpoint: Checkpoint = self.call("POST", "/v1/fleet/checkpoint", json!({ "nonce": nonce }))?;
        let state = cache.finish(&checkpoint, &nonce, clock()?, self.pin.0)?.clone();
        self.pin = (checkpoint.count, checkpoint.head);
        Ok(Snapshot { state, records, checkpoint })
    }
    pub fn prepare(&self, snapshot: &Snapshot, privacy: &DevicePrivacy, subject: &dyn Speaker, operation: Operation, scope: Key) -> Result<Prepared, String> {
        let mut prepared = self.prepare_inner(snapshot, privacy, subject.public(), operation, scope)?;
        let proof = B64.decode(&prepared.submission.proof).map_err(|_| "prepared proof encoding")?;
        prepared.attach_box_signature(&hex::encode(subject.sign(&admission::participation_bytes(&prepared.submission.challenge.context, &proof))))?;
        Ok(prepared)
    }
    pub fn prepare_unsigned_box(&self, snapshot: &Snapshot, privacy: &DevicePrivacy, box_key: Key, scope: Key) -> Result<Prepared, String> {
        self.prepare_inner(snapshot, privacy, box_key, Operation::EnrollBox, scope)
    }
    fn prepare_inner(&self, snapshot: &Snapshot, privacy: &DevicePrivacy, subject: Key, operation: Operation, scope: Key) -> Result<Prepared, String> {
        if !matches!(operation, Operation::EnrollBox | Operation::EnrollJob) { return Err("use the saved owner opening for lifecycle changes".into()); }
        #[derive(Deserialize)] struct Parameters { epoch: Epoch, names_count: u64 }
        let p: Parameters = self.call("POST", "/v1/fleet/parameters", json!({}))?;
        if p.names_count != snapshot.checkpoint.count { return Err("accounts changed; refresh the public snapshot".into()); }
        verify_epoch(&self.fleet, &self.admins, &snapshot.records, &p.epoch)?;
        let action = Action { operation, subject, scope };
        let challenge = self.challenge(snapshot, &action, p.epoch.id)?;
        let roster = snapshot.state.privacy_roster();
        let member = roster.iter().find(|m| m.device == privacy.signing.public()).ok_or("this device is not currently eligible for enrollment")?;
        let opening = Secret::random(&mut OsRng);
        let ct = ownership::encrypt(&self.fleet, &member.account, &p.epoch.public, &opening).map_err(|_| "cannot encrypt owner")?;
        let proof = ownership::prove(&challenge.context, &roster, &p.epoch.public, &ct, &privacy.signing, &opening, &mut OsRng).map_err(|_| "cannot prove current owner")?.bytes();
        Ok(Prepared { submission: Submission { action, challenge, proof: B64.encode(proof), signature: String::new() }, opening, epoch: p.epoch })
    }
    fn challenge(&self, snapshot: &Snapshot, action: &Action, epoch: u64) -> Result<Challenge, String> {
        let c: Challenge = self.call("POST", "/v1/fleet/challenge", serde_json::to_value(action).map_err(|e| e.to_string())?)?;
        let raw = hex::decode(&c.signature).map_err(|_| "challenge signature encoding")?;
        let signature: [u8; 64] = raw.try_into().map_err(|_| "challenge signature length")?;
        if c.context.fleet != self.fleet || c.context.roster_revision != snapshot.checkpoint.count || c.context.admin_epoch != epoch || c.context.box_key != action.subject || c.context.purpose != admission::action_digest(&self.fleet, action) ||
            c.context.expires_at <= snapshot.checkpoint.issued_at || c.context.expires_at > snapshot.checkpoint.expires_at.saturating_add(admission::CHALLENGE_SECONDS) ||
            !ed_ok(&self.names_key, &admission::context_bytes(&c.context), &signature) { return Err("ownership challenge does not match checked intent".into()); }
        Ok(c)
    }
    pub fn submit(&self, prepared: &Prepared) -> Result<Owned, String> {
        #[derive(Deserialize)] struct Applied { record: Owned }
        let answer: Applied = self.call("POST", "/v1/fleet/apply", serde_json::to_value(&prepared.submission).map_err(|e| e.to_string())?)?;
        if answer.record.key != prepared.submission.action.subject || answer.record.context != prepared.submission.challenge.context { return Err("authority returned a different ownership record".into()); }
        Ok(answer.record)
    }
    pub fn lifecycle(&self, saved: &Prepared, snapshot: &Snapshot, privacy: &DevicePrivacy, operation: Operation) -> Result<Owned, String> {
        if matches!(operation, Operation::EnrollBox | Operation::EnrollJob) { return Err("enrollment is not a departure notification".into()); }
        verify_epoch(&self.fleet, &self.admins, &snapshot.records, &saved.epoch)?;
        let action = Action { operation, subject: saved.submission.action.subject, scope: saved.submission.action.scope };
        let challenge = self.challenge(snapshot, &action, saved.epoch.id)?;
        let roster = snapshot.state.privacy_roster();
        let member = roster.iter().find(|m| m.device == privacy.signing.public()).ok_or("device is not eligible to control this box")?;
        let ct = ownership::encrypt(&self.fleet, &member.account, &saved.epoch.public, &saved.opening).map_err(|_| "owner ciphertext")?;
        let proof = ownership::prove(&challenge.context, &roster, &saved.epoch.public, &ct, &privacy.signing, &saved.opening, &mut OsRng).map_err(|_| "current owner proof")?.bytes();
        let expected = match action.operation { Operation::Pause => admission::Lifecycle::Paused, Operation::Retire => admission::Lifecycle::Retired, Operation::Resume => admission::Lifecycle::Active, _ => unreachable!() };
        let submission = Submission { action, challenge, proof: B64.encode(proof), signature: String::new() };
        #[derive(Deserialize)] struct Applied { record: Owned }
        let answer: Applied = self.call("POST", "/v1/fleet/apply", serde_json::to_value(&submission).map_err(|e| e.to_string())?)?;
        if answer.record.key != submission.action.subject || answer.record.ciphertext != ct || answer.record.revision != submission.challenge.context.box_revision.checked_add(1).ok_or("box revision exhausted")? || answer.record.lifecycle != expected {
            return Err("authority did not acknowledge this lifecycle notification".into());
        }
        Ok(answer.record)
    }
}

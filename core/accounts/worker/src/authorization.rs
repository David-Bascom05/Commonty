//! Short scoped controller receipts following separately checked enrollment.
//! A job key is ephemeral, not an account/device key. Owner-only admission
//! proves equality of encrypted owners, without publishing either identity.
use crate::{admission::{Book, Kind, Lifecycle, Owned}, fleet::{self, Authorization, Quota, Target}, ownership::{self, SameOwner}, wire::ed_ok};
use commonty_accounts_core::{admission::fresh, log::Key};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerTarget { pub box_key: Key, pub proof: SameOwner }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub subject: Key,
    pub scope: Key,
    pub enrollment_scope: Key,
    pub minutes: u64,
    pub names_count: u64,
    pub registry_revision: u64,
    pub nonce: Key,
    pub issued_at: u64,
    pub expires_at: u64,
    pub targets: Vec<OwnerTarget>,
    pub signature: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxRequest {
    pub subject: Key, pub scope: Key, pub names_count: u64, pub registry_revision: u64,
    pub nonce: Key, pub issued_at: u64, pub expires_at: u64, pub signature: String,
}
pub fn box_request_bytes(fleet: &Key, r: &BoxRequest) -> Vec<u8> {
    let mut b = b"commonty current box control admission v1\0".to_vec();
    for k in [fleet, &r.subject, &r.scope, &r.nonce] { b.extend_from_slice(k); }
    for n in [r.names_count, r.registry_revision, r.issued_at, r.expires_at] { b.extend_from_slice(&n.to_be_bytes()); } b
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject { pub key: Key, pub kind: Kind, pub lifecycle: Lifecycle, pub revision: u64, pub grant_digest: Key }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleSnapshot {
    pub fleet: Key, pub revision: u64, pub names_count: u64, pub issued_at: u64, pub expires_at: u64,
    pub nonce: Key, pub subjects: Vec<Subject>, pub signature: String,
}
pub fn lifecycle_bytes(s: &LifecycleSnapshot) -> Vec<u8> {
    let mut b = b"commonty complete opaque lifecycle snapshot v1\0".to_vec();
    b.extend_from_slice(&s.fleet); b.extend_from_slice(&s.nonce);
    for n in [s.revision, s.names_count, s.issued_at, s.expires_at, s.subjects.len() as u64] { b.extend_from_slice(&n.to_be_bytes()); }
    for s in &s.subjects {
        b.extend_from_slice(&s.key); b.extend_from_slice(&s.revision.to_be_bytes()); b.extend_from_slice(&s.grant_digest);
        b.push(match s.kind { Kind::Box => 0, Kind::Job => 1 });
        b.push(match s.lifecycle { Lifecycle::Active => 0, Lifecycle::Paused => 1, Lifecycle::Retired => 2, Lifecycle::Revoked => 3 });
    } b
}
pub fn verify_lifecycle(s: &LifecycleSnapshot, fleet: &Key, names_key: &Key, nonce: &Key, now: u64, revision_floor: u64, names_floor: u64) -> Result<(), String> {
    if s.fleet != *fleet || s.nonce != *nonce || s.revision < revision_floor || s.names_count < names_floor || !fresh(s.issued_at, s.expires_at, now, fleet::FRESH_SECONDS) ||
        s.subjects.len() > crate::admission::RECORDS_MAX || s.subjects.windows(2).any(|w| w[0].key >= w[1].key) { return Err("lifecycle snapshot is stale or noncanonical".into()); }
    let sig: [u8; 64] = hex::decode(&s.signature).map_err(|_| "snapshot signature encoding")?.try_into().map_err(|_| "snapshot signature length")?;
    if !ed_ok(names_key, &lifecycle_bytes(s), &sig) { return Err("lifecycle snapshot signature invalid".into()); } Ok(())
}

pub fn target(record: &Owned) -> Target {
    let mut h = Sha256::new(); h.update(b"commonty current enrolled target v1\0");
    h.update(record.key); h.update(record.revision.to_be_bytes()); h.update(record.proof_digest);
    h.update(record.context.admin_epoch.to_be_bytes()); h.update(record.scope);
    Target { box_key: record.key, epoch: record.revision, grant_digest: h.finalize().into() }
}

/// This context scopes equality disclosure to one exact job and consuming
/// controller challenge. It cannot authorize a new job or a newer box epoch.
pub fn equality_context(fleet: &Key, request: &Request, record: &Owned) -> Vec<u8> {
    let mut b = b"commonty own hardware job authorization v1\0".to_vec();
    for k in [fleet, &request.subject, &request.scope, &request.enrollment_scope, &request.nonce, &record.key, &record.proof_digest] { b.extend_from_slice(k); }
    for n in [request.names_count, request.registry_revision, request.issued_at, request.expires_at, request.minutes, record.revision] { b.extend_from_slice(&n.to_be_bytes()); }
    b
}

pub fn request_bytes(fleet: &Key, r: &Request) -> Vec<u8> {
    let mut b = b"commonty scoped own hardware request v1\0".to_vec();
    for k in [fleet, &r.subject, &r.scope, &r.enrollment_scope, &r.nonce] { b.extend_from_slice(k); }
    for n in [r.names_count, r.registry_revision, r.issued_at, r.expires_at, r.minutes, r.targets.len() as u64] { b.extend_from_slice(&n.to_be_bytes()); }
    for t in &r.targets { for k in [&t.box_key, &t.proof.challenge, &t.proof.left_response, &t.proof.right_response] { b.extend_from_slice(k); } }
    b
}

impl Book {
    pub fn lifecycle(&self, fleet: &Key, nonce: Key, signer: &SigningKey, now: u64) -> Result<LifecycleSnapshot, String> {
        let subjects = self.records.values().map(|r| Subject { key: r.key, kind: r.kind.clone(), lifecycle: r.lifecycle.clone(), revision: r.revision, grant_digest: target(r).grant_digest }).collect();
        let mut s = LifecycleSnapshot { fleet: *fleet, revision: self.revision, names_count: self.names_count, issued_at: now,
            expires_at: now.checked_add(fleet::FRESH_SECONDS).ok_or("clock overflow")?, nonce, subjects, signature: String::new() };
        s.signature = hex::encode(signer.sign(&lifecycle_bytes(&s)).to_bytes()); Ok(s)
    }
    pub fn authorize_box(&self, fleet: &Key, r: &BoxRequest, signer: &SigningKey, now: u64) -> Result<Authorization, String> {
        if r.names_count != self.names_count || r.registry_revision != self.revision || !fresh(r.issued_at, r.expires_at, now, fleet::FRESH_SECONDS) { return Err("box admission is stale".into()); }
        let record = self.records.get(&hex::encode(r.subject)).ok_or("box is not enrolled")?;
        if record.kind != Kind::Box || record.lifecycle != Lifecycle::Active { return Err("box is unavailable".into()); }
        let sig: [u8; 64] = hex::decode(&r.signature).map_err(|_| "box signature encoding")?.try_into().map_err(|_| "box signature length")?;
        if !ed_ok(&record.key, &box_request_bytes(fleet, r), &sig) { return Err("box did not sign this control admission".into()); }
        let mut a = Authorization { fleet: *fleet, subject: r.subject, scope: r.scope, targets: vec![target(record)], policy_revision: self.revision,
            issued_at: now, expires_at: r.expires_at, nonce: r.nonce, quota: None, signature: String::new() };
        a.signature = hex::encode(signer.sign(&fleet::authorization_bytes(&a)).to_bytes()); Ok(a)
    }
    pub fn authorize_owner(&self, fleet: &Key, r: &Request, signer: &SigningKey, now: u64) -> Result<Authorization, String> {
        if r.names_count != self.names_count || r.registry_revision != self.revision || !fresh(r.issued_at, r.expires_at, now, fleet::FRESH_SECONDS) {
            return Err("authorization snapshot or challenge is stale".into());
        }
        if r.minutes == 0 || r.minutes > 10080 || r.targets.is_empty() || r.targets.len() > 32 || r.targets.windows(2).any(|w| w[0].box_key >= w[1].box_key) { return Err("authorization requires bounded runtime and sorted distinct bounded targets".into()); }
        let job = self.records.get(&hex::encode(r.subject)).ok_or("job is not enrolled")?;
        if job.kind != Kind::Job || job.lifecycle != Lifecycle::Active || job.scope != r.enrollment_scope { return Err("job is revoked or has another immutable enrollment scope".into()); }
        let sig: [u8; 64] = hex::decode(&r.signature).map_err(|_| "job signature encoding")?.try_into().map_err(|_| "job signature length")?;
        if !ed_ok(&job.key, &request_bytes(fleet, r), &sig) { return Err("job did not authorize this request".into()); }
        let job_epoch = self.epoch(job.context.admin_epoch)?;
        let mut targets = Vec::new();
        for item in &r.targets {
            let record = self.records.get(&hex::encode(item.box_key)).ok_or("target is not enrolled")?;
            if record.kind != Kind::Box || record.lifecycle != Lifecycle::Active { return Err("target is unavailable".into()); }
            ownership::verify_same(&job.ciphertext, &record.ciphertext, &job_epoch.public, &self.epoch(record.context.admin_epoch)?.public,
                &equality_context(fleet, r, record), &item.proof).map_err(|_| "target is not proved to have the job submitter's owner")?;
            targets.push(target(record));
        }
        let mut bucket = Sha256::new(); bucket.update(b"commonty owner only reservation v1\0"); bucket.update(fleet); bucket.update(r.subject); bucket.update(r.scope); bucket.update(r.nonce);
        let mut a = Authorization { fleet: *fleet, subject: r.subject, scope: r.scope, targets, policy_revision: self.revision,
            issued_at: now, expires_at: r.expires_at, nonce: r.nonce,
            quota: Some(Quota { bucket: bucket.finalize().into(), period: 0, limit_minutes: 0, reserved_minutes: r.minutes, owner_only: true }), signature: String::new() };
        a.signature = hex::encode(signer.sign(&fleet::authorization_bytes(&a)).to_bytes()); Ok(a)
    }
}

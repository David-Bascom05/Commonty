//! Installed-owner orchestration. Named account/device credentials are used
//! only by the anonymous enrollment proof; controller and box calls use a fresh
//! per-job key. Persistence callbacks receive already device-sealed bytes.
use crate::{
    start::{Evidence, Permit, Pins},
    transport::{self, Delivery, Material, Stage},
    *,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use commonty_accounts::{
    enrollment::{Enrollment, Prepared},
    fleet::DevicePrivacy,
};
use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    engine::Approval,
    protocol::{AttemptResult, JobAssignment, JobSubmission, CI_SERVICE},
    scheduler::Job as RemoteJob,
    wire::Envelope,
};
use ed25519_dalek::{Signer, SigningKey};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{Read, Write};
use zeroize::{Zeroize, Zeroizing};

pub trait Transport: Send + Sync {
    fn call(&self, origin: &str, method: &str, path: &str, body: &[u8]) -> Result<Vec<u8>, String>;
}
impl<T: commonty_accounts::transport::Transport + ?Sized> Transport for T {
    fn call(&self, origin: &str, method: &str, path: &str, body: &[u8]) -> Result<Vec<u8>, String> {
        let reply = self.ci_request(origin, method, path, body)?;
        if reply.status != 200 {
            return Err(format!("CI service refused request ({})", reply.status));
        }
        Ok(reply.body)
    }
}
/// Implementations must atomically persist ciphertext before returning success.
/// The app also synchronizes it through the account's encrypted storage.
pub trait Vault {
    fn save(&self, job: &str, sealed: &[u8]) -> Result<(), String>;
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Controller {
    pub origin: String,
    pub fleet: String,
    pub key: String,
    pub epoch: u64,
    pub authority: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    input: Input,
    subject: [u8; 32],
    source_key: [u8; 32],
    output_key: [u8; 32],
    manifest_key: [u8; 32],
    manifest: Vec<u8>,
    source_length: u64,
    enrollment: Option<Vec<u8>>,
    #[serde(default)]
    quota: Option<commonty_accounts::quota::Reservation>,
    sequence: u64,
    controller_epoch: u64,
    policy_revision: u64,
    accounts_pin: (u64, [u8; 32]),
}
impl Drop for Saved {
    fn drop(&mut self) {
        self.subject.zeroize();
        self.source_key.zeroize();
        self.output_key.zeroize();
        self.manifest_key.zeroize();
        if let Some(bytes) = &mut self.enrollment {
            bytes.zeroize();
        }
    }
}
pub struct Job {
    saved: Saved,
}
fn random() -> Result<[u8; 32], String> {
    let mut r = [0; 32];
    getrandom::getrandom(&mut r).map_err(|e| e.to_string())?;
    Ok(r)
}
fn now() -> Result<u64, String> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|e| e.to_string())
}
fn key(s: &str) -> Result<[u8; 32], String> {
    hex::decode(s)
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "key length".into())
}
struct Hashed<W> {
    writer: W,
    hash: sha2::Sha256,
    length: u64,
}
impl<W: Write> Write for Hashed<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = self.writer.write(b)?;
        self.hash.update(&b[..n]);
        self.length = self
            .length
            .checked_add(n as u64)
            .ok_or_else(|| std::io::Error::other("source length overflow"))?;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}
impl Job {
    /// `source` is an authorized, exact-revision Git bundle. The caller stores
    /// only the resulting ciphertext and persists this sealed job before enroll.
    pub fn create(
        mut input: Input,
        source: impl Read,
        encrypted: impl Write,
    ) -> Result<Self, String> {
        input.job = hex::encode(random()?);
        let source_key = random()?;
        let subject = random()?;
        let mut output = Hashed {
            writer: encrypted,
            hash: sha2::Sha256::new(),
            length: 0,
        };
        blob::seal(source, &mut output, &source_key, &key(&input.job)?)?;
        output.flush().map_err(|e| e.to_string())?;
        input.source = hex::encode(output.hash.finalize());
        input.validate()?;
        let signed = sign_input(&input, &SigningKey::from_bytes(&subject))?;
        let manifest_key = random()?;
        let manifest = seal_input(
            &serde_json::to_vec(&signed).map_err(|e| e.to_string())?,
            &manifest_key,
            &input.job,
        )?;
        Ok(Self {
            saved: Saved {
                input,
                subject,
                source_key,
                output_key: random()?,
                manifest_key,
                manifest,
                source_length: output.length,
                enrollment: None,
                quota: None,
                sequence: 0,
                controller_epoch: 0,
                policy_revision: 0,
                accounts_pin: (0, [0; 32]),
            },
        })
    }
    pub fn id(&self) -> &str {
        &self.saved.input.job
    }
    pub fn input(&self) -> &Input {
        &self.saved.input
    }
    pub fn accounts_pin(&self) -> (u64, [u8; 32]) {
        self.saved.accounts_pin
    }
    fn signer(&self) -> SigningKey {
        SigningKey::from_bytes(&self.saved.subject)
    }
    fn subject(&self) -> String {
        hex::encode(self.signer().verifying_key().as_bytes())
    }
    pub fn persist(&self, recipient: &[u8; 32], vault: &dyn Vault) -> Result<(), String> {
        let plain = Zeroizing::new(serde_json::to_vec(&self.saved).map_err(|e| e.to_string())?);
        let sealed = crypto_box::PublicKey::from_bytes(*recipient)
            .seal(&mut crypto_box::aead::OsRng, &plain)
            .map_err(|_| "cannot seal owner CI state")?;
        vault.save(self.id(), &sealed)
    }
    /// Call only inside the device's unlocked key guard, with freshly unsealed
    /// bytes. A copied ciphertext alone gives no authority to resume a job.
    pub fn from_protected(bytes: &[u8]) -> Result<Self, String> {
        let saved: Saved = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        saved.input.validate()?;
        let plain = Zeroizing::new(open_input(
            &saved.manifest,
            &saved.manifest_key,
            &saved.input.job,
        )?);
        let signed: Signed = serde_json::from_slice(&plain).map_err(|e| e.to_string())?;
        if verify_input(
            &signed,
            &SigningKey::from_bytes(&saved.subject).verifying_key(),
        )? != saved.input
        {
            return Err("saved CI manifest/key mismatch".into());
        }
        if saved.source_length == 0 {
            return Err("empty encrypted CI source".into());
        }
        Ok(Self { saved })
    }
    fn submission(&self) -> JobSubmission {
        JobSubmission {
            id: self.id().into(),
            service: CI_SERVICE,
            manifest: digest(&self.saved.manifest),
            architecture: Some(self.input().architecture()),
            capabilities: self.input().capabilities(),
            requirements: self.saved.input.requirements.clone(),
            effect: self.saved.input.effect,
            authorization: vec![],
        }
    }
    /// The caller first persists the reduced sealed wallet, then attaches this
    /// reservation before any network request. A lost reply reuses this bucket.
    pub fn reserve_foreign(
        &mut self,
        reservation: commonty_accounts::quota::Reservation,
    ) -> Result<(), String> {
        if self.input().private
            || self.input().deployment
            || !self.input().secrets.is_empty()
            || reservation.minutes != self.input().timeout_seconds.div_ceil(60)
        {
            return Err("foreign reservation does not match a public, material-free job".into());
        }
        if self
            .saved
            .quota
            .as_ref()
            .is_some_and(|q| q.bucket != reservation.bucket)
        {
            return Err("finalize the existing foreign reservation before replacing it".into());
        }
        self.saved.quota = Some(reservation);
        Ok(())
    }
    /// Authenticated output is written to private staging; callers publish only
    /// after this returns, since a truncated stream may have emitted a prefix.
    pub fn open_output(
        &self,
        purpose: &str,
        encrypted: impl Read,
        output: impl Write,
    ) -> Result<(), String> {
        if !matches!(purpose, "log" | "artifacts") {
            return Err("invalid CI output purpose".into());
        }
        let scope = sha2::Sha256::digest(
            format!("commonty-ci-output/v1\0{}\0{purpose}", self.id()).as_bytes(),
        )
        .into();
        blob::open(encrypted, output, &self.saved.output_key, &scope)
    }
    fn prepared(&self) -> Result<Prepared, String> {
        Prepared::from_protected(
            self.saved
                .enrollment
                .as_ref()
                .ok_or("CI job must be enrolled before submission")?,
        )
    }
}

pub struct Session<'a> {
    pub controller: &'a Controller,
    pub transport: &'a dyn Transport,
    pub recipient: [u8; 32],
    pub vault: &'a dyn Vault,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub assignment: JobAssignment,
    pub box_key: String,
    pub endpoint: Option<String>,
}
pub enum Placement<'a> {
    Owned(&'a [&'a Prepared]),
    Public(&'a [[u8; 32]]),
}
impl Session<'_> {
    fn save(&self, job: &Job) -> Result<(), String> {
        job.persist(&self.recipient, self.vault)
    }
    fn exchange<T: DeserializeOwned>(
        &self,
        job: &mut Job,
        operation: &str,
        nonce: String,
        expires: u64,
        payload: String,
    ) -> Result<T, String> {
        let mut request = ClientRequest {
            subject: job.subject(),
            nonce,
            expires,
            operation: operation.into(),
            payload,
            signature: String::new(),
        };
        request.signature = hex::encode(
            job.signer()
                .sign(&request.bytes(&self.controller.fleet)?)
                .to_bytes(),
        );
        let reply: Envelope = serde_json::from_slice(&self.transport.call(
            &self.controller.origin,
            "POST",
            "/v2/client",
            &serde_json::to_vec(&request).map_err(|e| e.to_string())?,
        )?)
        .map_err(|e| e.to_string())?;
        self.check_reply(job, &reply)?;
        serde_json::from_str(&reply.payload).map_err(|e| e.to_string())
    }
    fn check_reply(&self, job: &mut Job, reply: &Envelope) -> Result<(), String> {
        reply.verify(
            &self.controller.key,
            &self.controller.fleet,
            &job.subject(),
            now()?,
        )?;
        if reply.epoch != self.controller.epoch
            || reply.sender != 0
            || reply.operation != "client-v2"
            || reply.epoch < job.saved.controller_epoch
            || (reply.epoch == job.saved.controller_epoch && reply.sequence <= job.saved.sequence)
        {
            return Err("obsolete or unrelated controller reply".into());
        }
        job.saved.sequence = reply.sequence;
        job.saved.controller_epoch = reply.epoch;
        self.save(job)
    }
    fn challenge(&self, job: &mut Job) -> Result<Challenge, String> {
        let challenge: Challenge = self.exchange(
            job,
            "challenge",
            hex::encode(random()?),
            now()?.saturating_add(30),
            "null".into(),
        )?;
        if challenge.subject != job.subject()
            || challenge.expires <= now()?
            || !commonty_control_worker::protocol::reference(&challenge.nonce)
        {
            return Err("controller challenge differs from job".into());
        }
        Ok(challenge)
    }
    fn call<T: DeserializeOwned>(
        &self,
        job: &mut Job,
        operation: &str,
        payload: impl Serialize,
    ) -> Result<T, String> {
        let c = self.challenge(job)?;
        self.exchange(
            job,
            operation,
            c.nonce,
            c.expires,
            serde_json::to_string(&payload).map_err(|e| e.to_string())?,
        )
    }
    pub fn enroll(
        &self,
        job: &mut Job,
        authority: &mut Enrollment,
        privacy: &DevicePrivacy,
    ) -> Result<(), String> {
        // Persist the new subject and source keys even if no network is up.
        self.save(job)?;
        let snapshot = authority.snapshot()?;
        job.saved.accounts_pin = authority.pin();
        self.save(job)?;
        if let Some(bytes) = &job.saved.enrollment {
            let prepared = Prepared::from_protected(bytes)?;
            if authority.is_enrolled(&snapshot, &prepared)? {
                return Ok(());
            }
        }
        let prepared = authority.prepare(
            &snapshot,
            privacy,
            &job.signer(),
            commonty_accounts_worker::admission::Operation::EnrollJob,
            key(&job.submission().scope_digest()?)?,
        )?;
        job.saved.enrollment = Some(prepared.protected_bytes()?.to_vec());
        self.save(job)?;
        authority.submit(&prepared)?;
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    fn authorize(
        &self,
        job: &Job,
        authority: &Enrollment,
        snapshot: &commonty_accounts::enrollment::Snapshot,
        placement: Placement<'_>,
        scope: [u8; 32],
        nonce: [u8; 32],
        minutes: u64,
    ) -> Result<commonty_accounts_worker::fleet::Authorization, String> {
        match placement {
            Placement::Owned(targets) => authority.authorize_owner(
                snapshot,
                &job.prepared()?,
                &job.signer(),
                targets,
                scope,
                nonce,
                minutes,
            ),
            Placement::Public(targets) => {
                if job.input().private || job.input().deployment || !job.input().secrets.is_empty()
                {
                    return Err("private code and protected material require owned hardware".into());
                }
                let quota = job
                    .saved
                    .quota
                    .as_ref()
                    .ok_or("foreign quota unavailable; waiting for owned hardware")?;
                if quota.minutes != minutes {
                    return Err("foreign runtime reservation differs".into());
                }
                authority.authorize_foreign(
                    snapshot,
                    &job.prepared()?,
                    &job.signer(),
                    targets,
                    scope,
                    nonce,
                    quota,
                )
            }
        }
    }
    pub fn submit(
        &self,
        job: &mut Job,
        authority: &mut Enrollment,
        placement: Placement<'_>,
        renew: bool,
    ) -> Result<(), String> {
        self.save(job)?;
        let challenge = self.challenge(job)?;
        let snapshot = authority.snapshot()?;
        job.saved.accounts_pin = authority.pin();
        self.save(job)?;
        let mut submission = job.submission();
        let grant = self.authorize(
            job,
            authority,
            &snapshot,
            placement,
            key(&submission.scope_digest()?)?,
            key(&challenge.nonce)?,
            job.input().timeout_seconds.div_ceil(60),
        )?;
        job.saved.policy_revision = job.saved.policy_revision.max(grant.policy_revision);
        self.save(job)?;
        submission.authorization = serde_json::to_vec(&grant).map_err(|e| e.to_string())?;
        let _: String = self.exchange(
            job,
            if renew { "renew" } else { "submit" },
            challenge.nonce,
            challenge.expires,
            serde_json::to_string(&submission).map_err(|e| e.to_string())?,
        )?;
        Ok(())
    }
    pub fn inspect(&self, job: &mut Job) -> Result<RemoteJob, String> {
        let id = job.id().to_string();
        let result: RemoteJob = self.call(job, "inspect", id)?;
        if result.submission.scope_digest() != job.submission().scope_digest()
            || result.scope.result_key != job.subject()
        {
            return Err("controller returned another CI job".into());
        }
        Ok(result)
    }
    pub fn target(&self, job: &mut Job, assignment: u64) -> Result<Target, String> {
        let target: Target = self.call(job, "target", assignment)?;
        let a = &target.assignment;
        if a.id != assignment
            || a.job != job.id()
            || a.subject != job.subject()
            || a.manifest != job.submission().manifest
            || a.requirements != job.input().requirements
            || a.effect != job.input().effect
            || a.architecture.as_ref() != Some(&job.input().architecture())
            || a.capabilities != job.input().capabilities()
        {
            return Err("controller target changed immutable CI input".into());
        }
        Ok(target)
    }
    fn pins(&self, job: &Job, target: &Target) -> Pins {
        Pins {
            fleet: self.controller.fleet.clone(),
            controller: self.controller.key.clone(),
            controller_epoch: self.controller.epoch,
            authority: self.controller.authority.clone(),
            minimum_policy_revision: job.saved.policy_revision,
            target: target.box_key.clone(),
        }
    }
    /// Release only to the exact target after both owner eligibility and box
    /// encryption metadata verify. `execute=false` only prepares an upload.
    pub fn deliver(
        &self,
        job: &mut Job,
        authority: &mut Enrollment,
        owned: Option<&Prepared>,
        target: &Target,
        execute: bool,
        materials: Vec<Material>,
    ) -> Result<(), String> {
        let endpoint = target
            .endpoint
            .as_deref()
            .ok_or("assigned box has no data endpoint")?;
        let pins = self.pins(job, target);
        let info: transport::TransportInfo = serde_json::from_slice(&self.transport.call(
            endpoint,
            "GET",
            "/v1/ci/transport",
            &[],
        )?)
        .map_err(|e| e.to_string())?;
        info.verify(&pins.fleet, &pins.target, &target.assignment)?;
        let signed = sign_input(job.input(), &job.signer())?;
        let input_hash = digest(&serde_json::to_vec(&signed).map_err(|e| e.to_string())?);
        let challenge = self.challenge(job)?;
        let snapshot = authority.snapshot()?;
        job.saved.accounts_pin = authority.pin();
        self.save(job)?;
        let own = owned.into_iter().collect::<Vec<_>>();
        let public = [key(&target.box_key)?];
        let placement = if owned.is_some() {
            Placement::Owned(&own)
        } else {
            Placement::Public(&public)
        };
        let receipt = self.authorize(
            job,
            authority,
            &snapshot,
            placement,
            key(&commonty_control_worker::protocol::start_scope(
                &target.assignment,
                &input_hash,
            )?)?,
            key(&challenge.nonce)?,
            target.assignment.budget_minutes,
        )?;
        job.saved.policy_revision = job.saved.policy_revision.max(receipt.policy_revision);
        self.save(job)?;
        let request = Permit {
            assignment: target.assignment.id,
            execute,
            input: input_hash.clone(),
            authorization: receipt,
        };
        let payload = serde_json::to_string(&request).map_err(|e| e.to_string())?;
        let mut call = ClientRequest {
            subject: job.subject(),
            nonce: challenge.nonce,
            expires: challenge.expires,
            operation: if execute { "start" } else { "prepare" }.into(),
            payload,
            signature: String::new(),
        };
        call.signature = hex::encode(
            job.signer()
                .sign(&call.bytes(&self.controller.fleet)?)
                .to_bytes(),
        );
        let permit: Envelope = serde_json::from_slice(&self.transport.call(
            &self.controller.origin,
            "POST",
            "/v2/client",
            &serde_json::to_vec(&call).map_err(|e| e.to_string())?,
        )?)
        .map_err(|e| e.to_string())?;
        self.check_reply(job, &permit)?;
        let granted: Permit = serde_json::from_str(&permit.payload).map_err(|e| e.to_string())?;
        if granted.execute != execute {
            return Err("controller changed prepare/start action".into());
        }
        let clock = now()?;
        let grant = sign_grant(
            &Grant {
                assignment: target.assignment.clone(),
                input_digest: input_hash,
                target_key: target.box_key.clone(),
                issued: clock,
                expires: granted
                    .authorization
                    .expires_at
                    .min(clock.saturating_add(30)),
                eligibility_receipt: digest(
                    &serde_json::to_vec(&granted.authorization).map_err(|e| e.to_string())?,
                ),
            },
            &job.signer(),
        )?;
        let delivery = Delivery {
            assignment: target.assignment.clone(),
            stage: Stage {
                manifest: job.saved.manifest.clone(),
                manifest_key: job.saved.manifest_key,
                evidence: Evidence {
                    permit,
                    input: signed,
                    grant,
                },
                source_length: job.saved.source_length,
                source_key: job.saved.source_key,
                output_key: job.saved.output_key,
                secrets: materials,
            },
        };
        let bytes = transport::seal(&delivery, &job.signer(), &info, &pins, now()?)?;
        self.transport
            .call(endpoint, "POST", "/v1/ci/stage", &bytes)?;
        Ok(())
    }
    pub fn upload(
        &self,
        job: &Job,
        target: &Target,
        mut encrypted: impl Read,
    ) -> Result<(), String> {
        let endpoint = target
            .endpoint
            .as_deref()
            .ok_or("assigned box has no data endpoint")?;
        let mut offset = 0;
        let mut hash = sha2::Sha256::new();
        loop {
            let mut bytes = vec![0; transport::CHUNK];
            let n = encrypted.read(&mut bytes).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            bytes.truncate(n);
            hash.update(&bytes);
            let mut request = transport::Chunk {
                attempt: attempt_id(&target.assignment),
                offset,
                bytes: STANDARD.encode(bytes),
                expires: now()?.saturating_add(30),
                signature: String::new(),
            };
            request.sign(&job.signer())?;
            #[derive(Deserialize)]
            struct Stored {
                offset: u64,
                complete: bool,
            }
            let stored: Stored = serde_json::from_slice(&self.transport.call(
                endpoint,
                "POST",
                "/v1/ci/blob-store",
                &serde_json::to_vec(&request).map_err(|e| e.to_string())?,
            )?)
            .map_err(|e| e.to_string())?;
            offset = offset
                .checked_add(n as u64)
                .ok_or("upload length overflow")?;
            // Duplicate earlier chunks may report a later durable prefix.
            if stored.offset < offset
                || stored.offset > job.saved.source_length
                || stored.complete != (stored.offset == job.saved.source_length)
            {
                return Err("invalid target upload progress".into());
            }
        }
        if offset != job.saved.source_length || hex::encode(hash.finalize()) != job.input().source {
            return Err("encrypted source differs from the saved job".into());
        }
        Ok(())
    }
    /// Ciphertext is streamed to caller-owned staging. Publish/download only
    /// after the whole digest and AEAD final record are checked.
    pub fn download(
        &self,
        job: &Job,
        target: &Target,
        digest: &str,
        mut output: impl Write,
    ) -> Result<(), String> {
        let endpoint = target
            .endpoint
            .as_deref()
            .ok_or("assigned box has no data endpoint")?;
        let mut offset = 0;
        let mut hash = sha2::Sha256::new();
        loop {
            let mut request = transport::Read {
                attempt: attempt_id(&target.assignment),
                digest: digest.into(),
                offset,
                limit: transport::CHUNK as u32,
                expires: now()?.saturating_add(30),
                signature: String::new(),
            };
            request.sign(&job.signer())?;
            #[derive(Deserialize)]
            struct Part {
                bytes: String,
                eof: bool,
            }
            let part: Part = serde_json::from_slice(&self.transport.call(
                endpoint,
                "POST",
                "/v1/ci/blob-read",
                &serde_json::to_vec(&request).map_err(|e| e.to_string())?,
            )?)
            .map_err(|e| e.to_string())?;
            if part.bytes.len() > transport::CHUNK.div_ceil(3) * 4 {
                return Err("oversized CI blob part".into());
            }
            let bytes = STANDARD.decode(part.bytes).map_err(|e| e.to_string())?;
            if bytes.is_empty() && !part.eof {
                return Err("CI blob stream made no progress".into());
            }
            offset = offset
                .checked_add(bytes.len() as u64)
                .ok_or("CI download length overflow")?;
            if offset > job.input().requirements.scratch_bytes {
                return Err("CI result exceeds admitted output size".into());
            }
            hash.update(&bytes);
            output.write_all(&bytes).map_err(|e| e.to_string())?;
            if part.eof {
                break;
            }
        }
        output.flush().map_err(|e| e.to_string())?;
        if hex::encode(hash.finalize()) != digest {
            return Err("CI result content hash differs".into());
        }
        Ok(())
    }
    pub fn cancel(&self, job: &mut Job) -> Result<(), String> {
        let id = job.id().to_string();
        let _: RemoteJob = self.call(job, "cancel", id)?;
        Ok(())
    }
    /// The caller must verify the requested OS, complete verdict, decrypted
    /// artifacts and policy. This authenticates a report, not a release grant.
    pub fn approve(
        &self,
        job: &mut Job,
        authority: &mut Enrollment,
        owned: Option<&Prepared>,
        target: &Target,
        output: &Output,
        mut candidate: AttemptResult,
    ) -> Result<(), String> {
        let signed = sign_input(job.input(), &job.signer())?;
        if !output.matches(
            &target.assignment,
            job.input(),
            &digest(&serde_json::to_vec(&signed).map_err(|e| e.to_string())?),
        ) || candidate.result != digest(&serde_json::to_vec(output).map_err(|e| e.to_string())?)
            || candidate.artifacts != output.artifacts
            || candidate.job != output.job
            || candidate.assignment != output.assignment
            || candidate.attempt != output.attempt
            || candidate.generation != output.generation
            || (job.input().effect == commonty_control_worker::protocol::EffectClass::Unknown
                && candidate.effect_outcome
                    != commonty_control_worker::protocol::EffectOutcome::Unknown)
        {
            return Err("candidate report binding mismatch".into());
        }
        approve_candidate(&mut candidate, &job.signer())?;
        let challenge = self.challenge(job)?;
        let snapshot = authority.snapshot()?;
        job.saved.accounts_pin = authority.pin();
        self.save(job)?;
        let own = owned.into_iter().collect::<Vec<_>>();
        let public = [key(&target.box_key)?];
        let placement = if owned.is_some() {
            Placement::Owned(&own)
        } else {
            Placement::Public(&public)
        };
        let auth = self.authorize(
            job,
            authority,
            &snapshot,
            placement,
            key(&commonty_control_worker::authority::approval_scope(
                &candidate,
            )?)?,
            key(&challenge.nonce)?,
            target.assignment.budget_minutes,
        )?;
        job.saved.policy_revision = job.saved.policy_revision.max(auth.policy_revision);
        self.save(job)?;
        let _: serde_json::Value = self.exchange(
            job,
            "approve",
            challenge.nonce,
            challenge.expires,
            serde_json::to_string(&Approval {
                result: candidate,
                authorization: auth,
            })
            .map_err(|e| e.to_string())?,
        )?;
        Ok(())
    }
}
/// Kept identical to the installed adapter's identity, without depending on the
/// execution-host crate from the trusted owner application.
pub fn attempt_id(a: &JobAssignment) -> String {
    digest(
        format!(
            "commonty-ci-attempt/v1\0{}:{}:{}:{}:{}",
            a.job, a.id, a.attempt, a.generation, a.box_epoch
        )
        .as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_control_worker::protocol::{EffectClass, ResourceRequest};
    use std::sync::Mutex;
    struct SavedVault(Mutex<Vec<u8>>);
    impl Vault for SavedVault {
        fn save(&self, _: &str, bytes: &[u8]) -> Result<(), String> {
            *self.0.lock().unwrap() = bytes.to_vec();
            Ok(())
        }
    }
    struct Offline;
    impl Transport for Offline {
        fn call(&self, _: &str, _: &str, _: &str, _: &[u8]) -> Result<Vec<u8>, String> {
            Err("offline".into())
        }
    }
    fn input() -> Input {
        Input {
            version: 1,
            job: "00".repeat(32),
            source: "00".repeat(32),
            revision: "33".repeat(20),
            workflow: ".commonty/workflows/test.yml".into(),
            workflow_digest: "44".repeat(32),
            job_name: "test".into(),
            engine_revision: ENGINE_REV.into(),
            target: crate::Target {
                os: Os::Linux,
                architecture: Architecture::X86_64,
                image: "55".repeat(32),
                entitlements: vec![],
            },
            requirements: ResourceRequest {
                cpu_millis: 1000,
                memory_bytes: 512 << 20,
                scratch_bytes: 1 << 30,
                named: vec![],
            },
            timeout_seconds: 60,
            private: true,
            deployment: false,
            fork: false,
            network: Network::None,
            effect: EffectClass::Pure,
            event: "push".into(),
            branch: "main".into(),
            secrets: vec![],
        }
    }
    #[test]
    fn persisted_owner_job_restores_exact_keys_and_manifest_without_plaintext_source() {
        let mut ciphertext = Vec::new();
        let job = Job::create(input(), &b"sensitive git bundle"[..], &mut ciphertext).unwrap();
        let private = crypto_box::SecretKey::from([9; 32]);
        let vault = SavedVault(Mutex::new(vec![]));
        job.persist(private.public_key().as_bytes(), &vault)
            .unwrap();
        let saved = vault.0.lock().unwrap();
        assert!(!saved.windows(20).any(|s| s == b"sensitive git bundle"));
        assert!(crypto_box::SecretKey::from([8; 32]).unseal(&saved).is_err());
        let plain = Zeroizing::new(private.unseal(&saved).unwrap());
        let recovered = Job::from_protected(&plain).unwrap();
        assert_eq!(recovered.id(), job.id());
        assert_eq!(recovered.submission(), job.submission());
        let mut source = Vec::new();
        blob::open(
            ciphertext.as_slice(),
            &mut source,
            &recovered.saved.source_key,
            &key(recovered.id()).unwrap(),
        )
        .unwrap();
        assert_eq!(source, b"sensitive git bundle");
        let mut altered: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        altered["input"]["revision"] = serde_json::json!("99".repeat(20));
        assert!(Job::from_protected(&serde_json::to_vec(&altered).unwrap()).is_err());
    }
    #[test]
    fn controller_reply_pin_survives_restart_and_rejects_old_epoch_and_other_subject() {
        let mut job = Job::create(input(), &b"bundle"[..], Vec::new()).unwrap();
        let signer = SigningKey::from_bytes(&[5; 32]);
        let controller = Controller {
            origin: "https://control.invalid".into(),
            fleet: "66".repeat(32),
            key: hex::encode(signer.verifying_key().as_bytes()),
            epoch: 2,
            authority: "77".repeat(32),
        };
        let secret = crypto_box::SecretKey::from([9; 32]);
        let vault = SavedVault(Mutex::new(vec![]));
        let session = Session {
            controller: &controller,
            transport: &Offline,
            recipient: *secret.public_key().as_bytes(),
            vault: &vault,
        };
        let unsigned = Envelope {
            fleet: controller.fleet.clone(),
            audience: job.subject(),
            sender: 0,
            epoch: 2,
            sequence: 7,
            expires: now().unwrap() + 30,
            operation: "client-v2".into(),
            payload: "null".into(),
            signature: String::new(),
        };
        let reply = unsigned.clone().sign(&signer).unwrap();
        session.check_reply(&mut job, &reply).unwrap();
        let plain = Zeroizing::new(secret.unseal(&vault.0.lock().unwrap()).unwrap());
        let mut restored = Job::from_protected(&plain).unwrap();
        assert!(session.check_reply(&mut restored, &reply).is_err());
        let mut old = unsigned.clone();
        old.epoch = 1;
        old.sequence = 100;
        assert!(session
            .check_reply(&mut restored, &old.sign(&signer).unwrap())
            .is_err());
        let mut wrong = unsigned.clone();
        wrong.sequence = 8;
        wrong.audience = "88".repeat(32);
        assert!(session
            .check_reply(&mut restored, &wrong.sign(&signer).unwrap())
            .is_err());
        let mut next = unsigned;
        next.sequence = 8;
        session
            .check_reply(&mut restored, &next.sign(&signer).unwrap())
            .unwrap();
        assert_eq!(restored.saved.sequence, 8);
    }
    #[test]
    fn private_job_cannot_attach_foreign_quota_and_output_purposes_do_not_mix() {
        let mut job = Job::create(input(), &b"bundle"[..], Vec::new()).unwrap();
        let quota = commonty_accounts::quota::Reservation {
            bucket: [7; 32],
            period: 1,
            minutes: 1,
            tokens: vec![],
        };
        assert!(job.reserve_foreign(quota).is_err());
        let scope =
            sha2::Sha256::digest(format!("commonty-ci-output/v1\0{}\0log", job.id()).as_bytes())
                .into();
        let mut encrypted = Vec::new();
        blob::seal(
            &b"retained log"[..],
            &mut encrypted,
            &job.saved.output_key,
            &scope,
        )
        .unwrap();
        let mut log = Vec::new();
        job.open_output("log", encrypted.as_slice(), &mut log)
            .unwrap();
        assert_eq!(log, b"retained log");
        assert!(job
            .open_output("artifacts", encrypted.as_slice(), Vec::new())
            .is_err());
        assert!(job
            .open_output("log", &encrypted[..encrypted.len() - 1], Vec::new())
            .is_err());
    }
    #[test]
    fn a_direct_http_transport_cannot_be_used_as_an_anonymous_ci_route() {
        let direct = commonty_accounts::transport::Http::new("https://users.invalid");
        assert!(Transport::call(
            &direct,
            "https://control.invalid",
            "POST",
            "/v2/client",
            b"{}"
        )
        .is_err());
    }
}

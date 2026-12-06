//! The serialized users-authority side of opaque ownership admission.
//! Persistent records contain ciphertext, box/job keys and lifecycle only.
//! Account identity is opened on admin clients, never with a backend key.
use crate::{fleet::{self, AdminCommand}, ownership::{self, Ciphertext, Context, Different, Knowledge, Proof}, service::{Reply, State, Writes}, wire::ed_ok};
use commonty_accounts_core::log::Key;
use commonty_accounts_core::admission as rules;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signer, SigningKey};
use rand_core::{CryptoRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const STORED: &str = "fleet:registry";
pub const NOTIFY: &str = "fleet:notify";
pub const EVIDENCE: &str = "~fleet-evidence:";
pub const REQUEST_MAX: usize = 600_000;
pub const RECORDS_MAX: usize = 4096;
pub const CHALLENGE_SECONDS: u64 = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lifecycle { Active, Paused, Retired, Revoked }
impl Lifecycle {
    fn rule(&self) -> rules::Lifecycle {
        match self { Self::Active => rules::Lifecycle::Active, Self::Paused => rules::Lifecycle::Paused, Self::Retired => rules::Lifecycle::Retired, Self::Revoked => rules::Lifecycle::Revoked }
    }
    fn from_rule(r: rules::Lifecycle) -> Self {
        match r { rules::Lifecycle::Active => Self::Active, rules::Lifecycle::Paused => Self::Paused, rules::Lifecycle::Retired => Self::Retired, rules::Lifecycle::Revoked => Self::Revoked }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind { Box, Job }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Owned {
    pub key: Key,
    pub kind: Kind,
    pub lifecycle: Lifecycle,
    pub revision: u64,
    pub context: Context,
    pub ciphertext: Ciphertext,
    pub proof_digest: Key,
    pub signature: String,
    pub scope: Key,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grant { pub way: Key, pub recipient: Key, pub sealed: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Epoch {
    pub id: u64,
    pub public: Key,
    pub admin_set: Key,
    pub grants: Vec<Grant>,
    pub possession: Knowledge,
    // The public encryption key itself must be client-admin authorized;
    // otherwise a malicious backend could substitute a key it can decrypt.
    #[serde(default)]
    pub authorization: Option<AdminCommand>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Book {
    pub revision: u64,
    pub names_count: u64,
    pub epochs: Vec<Epoch>,
    pub records: BTreeMap<String, Owned>,
    pub admin_sequences: BTreeMap<String, u64>,
    #[serde(skip)]
    pub evidence: BTreeMap<String, Option<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Operation { EnrollBox, EnrollJob, Pause, Retire, Resume }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Action { pub operation: Operation, pub subject: Key, pub scope: Key }

pub fn action_digest(fleet: &Key, action: &Action) -> Key {
    let tag = match action.operation { Operation::EnrollBox => 0, Operation::EnrollJob => 1, Operation::Pause => 2, Operation::Retire => 3, Operation::Resume => 4 };
    let mut h = Sha256::new(); h.update(b"commonty opaque lifecycle v1\0"); h.update(fleet); h.update([tag]); h.update(action.subject); h.update(action.scope); h.finalize().into()
}

pub fn context_bytes(c: &Context) -> Vec<u8> {
    let mut b = b"commonty ownership challenge v1\0".to_vec();
    for k in [&c.fleet, &c.box_key, &c.purpose, &c.nonce] { b.extend_from_slice(k); }
    for n in [c.roster_revision, c.admin_epoch, c.box_revision, c.expires_at] { b.extend_from_slice(&n.to_be_bytes()); }
    b
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Challenge { pub context: Context, pub signature: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Submission { pub action: Action, pub challenge: Challenge, pub proof: String, pub signature: String }

pub fn participation_bytes(context: &Context, proof: &[u8]) -> Vec<u8> {
    let mut b = b"commonty box or job participation v1\0".to_vec();
    b.extend_from_slice(&context_bytes(context)); b.extend_from_slice(&Sha256::digest(proof)); b
}

fn signed(key: &Key, bytes: &[u8], sig: &str) -> bool {
    let Ok(raw) = hex::decode(sig) else { return false };
    let Ok(sig) = <[u8; 64]>::try_from(raw.as_slice()) else { return false };
    ed_ok(key, bytes, &sig)
}

pub fn admin_set(state: &State) -> Result<Key, String> {
    let mut admins: Vec<_> = state.names.accounts.iter().filter(|a| state.current_admin(&a.key)).map(|a| a.key).collect();
    admins.sort();
    let mut h = Sha256::new(); h.update(b"commonty moderation admin recipients v1\0");
    for account in admins {
        h.update(account);
        let mut recipients: Vec<_> = state.privacy.iter().filter(|c| c.account == account && state.privacy_current(c)).collect();
        recipients.sort_by_key(|c| c.way);
        if recipients.is_empty() { return Err("a current admin must register a protected recipient before enrollment".into()); }
        h.update((recipients.len() as u64).to_be_bytes());
        for c in recipients { h.update(c.way); h.update(c.recipient); }
    }
    Ok(h.finalize().into())
}

pub fn epoch_scope(fleet: &Key, epoch: &Epoch) -> Key {
    let mut h = Sha256::new(); h.update(b"commonty moderation epoch v1\0"); h.update(fleet);
    h.update(epoch.id.to_be_bytes()); h.update(epoch.public); h.update(epoch.admin_set);
    h.update((epoch.grants.len() as u64).to_be_bytes());
    for g in &epoch.grants { h.update(g.way); h.update(g.recipient); h.update((g.sealed.len() as u64).to_be_bytes()); h.update(g.sealed.as_bytes()); }
    h.finalize().into()
}

impl Book {
    pub fn observe_names(&mut self, count: u64) -> Result<(), String> {
        if count < self.names_count { return Err("accounts log moved backwards".into()); }
        if count != self.names_count { self.bump()?; self.names_count = count; }
        Ok(())
    }
    fn bump(&mut self) -> Result<(), String> {
        self.revision = self.revision.checked_add(1).ok_or("fleet authority revision exhausted")?; Ok(())
    }
    pub fn save(&self, writes: &mut Writes) -> Result<(), String> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        if text.len() > 1_900_000 { return Err("fleet registry capacity reached; upgrade required".into()); }
        writes.put.insert(STORED.into(), text);
        writes.put.insert(NOTIFY.into(), self.revision.to_string()); Ok(())
    }
    pub fn active_epoch(&self, state: &State) -> Result<&Epoch, String> {
        let e = self.epochs.last().ok_or("admin encryption epoch is not initialized")?;
        if e.admin_set != admin_set(state)? { return Err("admin membership changed; rotate the encryption epoch before enrollment".into()); }
        Ok(e)
    }
    pub fn epoch(&self, id: u64) -> Result<&Epoch, String> { self.epochs.iter().find(|e| e.id == id).ok_or("unknown admin epoch".into()) }

    pub fn install_epoch(&mut self, state: &State, fleet: &Key, mut epoch: Epoch, command: &AdminCommand, now: u64) -> Result<(), String> {
        let scope = epoch_scope(fleet, &epoch);
        let seq = self.admin_sequences.get(&hex::encode(command.account)).copied().unwrap_or(0);
        fleet::verify_admin(state, command, fleet, self.names_count, &scope, now, seq)?;
        if epoch.id != self.epochs.last().map_or(Some(1), |e| e.id.checked_add(1)).ok_or("epoch exhausted")? || epoch.admin_set != admin_set(state)? {
            return Err("epoch is not the next current-admin epoch".into());
        }
        ownership::verify_possession(&epoch.public, &scope, &epoch.possession).map_err(|_| "epoch key possession is invalid")?;
        let mut recipients: Vec<_> = state.privacy.iter().filter(|c| state.current_admin(&c.account) && state.privacy_current(c)).map(|c| (c.way, c.recipient)).collect();
        recipients.sort();
        if epoch.grants.iter().map(|g| (g.way, g.recipient)).collect::<Vec<_>>() != recipients || epoch.grants.iter().any(|g| g.sealed.len() > 4096 || B64.decode(&g.sealed).is_err()) {
            return Err("epoch grants must cover every current protected admin recipient exactly once".into());
        }
        epoch.authorization = Some(command.clone());
        self.bump()?; self.epochs.push(epoch); self.admin_sequences.insert(hex::encode(command.account), command.sequence); Ok(())
    }

    pub fn challenge(&self, state: &State, fleet: &Key, action: &Action, signer: &SigningKey, now: u64, rng: &mut (impl CryptoRng + RngCore)) -> Result<Challenge, String> {
        let old = self.records.get(&hex::encode(action.subject));
        let (epoch, revision) = match action.operation {
            Operation::EnrollBox | Operation::EnrollJob => {
                if old.is_some() { return Err("this subject was already enrolled".into()); }
                (self.active_epoch(state)?.id, 0)
            }
            _ => { let r = old.ok_or("unknown subject")?; (r.context.admin_epoch, r.revision) }
        };
        let roster = state.privacy_roster();
        if roster.is_empty() || roster.len() > ownership::MAX_ROSTER { return Err("current privacy roster is empty or exceeds the supported capacity".into()); }
        let mut nonce = [0; 32]; rng.fill_bytes(&mut nonce);
        let context = Context { fleet: *fleet, roster_revision: self.names_count, admin_epoch: epoch, box_key: action.subject,
            box_revision: revision, purpose: action_digest(fleet, action), nonce, expires_at: now.checked_add(CHALLENGE_SECONDS).ok_or("clock overflow")? };
        let signature = hex::encode(signer.sign(&context_bytes(&context)).to_bytes());
        Ok(Challenge { context, signature })
    }

    pub fn submit(&mut self, state: &State, fleet: &Key, s: &Submission, authority: &Key, now: u64, writes: &mut Writes) -> Result<(), String> {
        let c = &s.challenge.context;
        if c.fleet != *fleet || c.roster_revision != self.names_count || c.box_key != s.action.subject || c.purpose != action_digest(fleet, &s.action) ||
            now >= c.expires_at || c.expires_at.saturating_sub(now) > CHALLENGE_SECONDS || !signed(authority, &context_bytes(c), &s.challenge.signature) {
            return Err("enrollment challenge is stale, changed or from another authority".into());
        }
        let roster = state.privacy_roster();
        if roster.is_empty() || roster.len() > ownership::MAX_ROSTER { return Err("unsupported current roster capacity".into()); }
        let expected = 64 + 96 * roster.len();
        if s.proof.len() != expected.div_ceil(3) * 4 { return Err("ownership proof has the wrong bounded size".into()); }
        let bytes = B64.decode(&s.proof).map_err(|_| "ownership proof encoding")?;
        let proof = Proof::from_bytes(&bytes, roster.len()).map_err(|_| "ownership proof size")?;
        if matches!(s.action.operation, Operation::EnrollBox | Operation::EnrollJob)
            && !signed(&s.action.subject, &participation_bytes(c, &bytes), &s.signature) {
            return Err("box or job did not co-sign this enrollment".into());
        }
        ownership::verify(c, &roster, &self.epoch(c.admin_epoch)?.public, &proof).map_err(|_| "ownership proof is invalid")?;
        let id = hex::encode(s.action.subject);
        match s.action.operation {
            Operation::EnrollBox | Operation::EnrollJob => {
                if self.records.contains_key(&id) || c.box_revision != 0 || self.active_epoch(state)?.id != c.admin_epoch { return Err("enrollment is no longer applicable".into()); }
                if self.records.len() >= RECORDS_MAX { return Err("opaque registry capacity reached; upgrade required".into()); }
                self.records.insert(id.clone(), Owned { key: s.action.subject, kind: if matches!(s.action.operation, Operation::EnrollBox) { Kind::Box } else { Kind::Job },
                    lifecycle: Lifecycle::Active, revision: 1, context: c.clone(), ciphertext: proof.ciphertext, proof_digest: Sha256::digest(&bytes).into(), signature: s.signature.clone(), scope: s.action.scope });
                // Full proof is retained separately and loaded for admin review,
                // not included in every cold-start registry or job receipt.
                writes.put.insert(format!("{EVIDENCE}{id}"), s.proof.clone());
            }
            _ => {
                let old = self.records.get_mut(&id).ok_or("unknown box")?;
                if old.kind != Kind::Box || old.revision != c.box_revision || old.ciphertext != proof.ciphertext { return Err("owner action is not for this current box".into()); }
                let change = match s.action.operation { Operation::Pause => rules::Change::Pause, Operation::Retire => rules::Change::Retire, Operation::Resume => rules::Change::Resume, _ => return Err("not a lifecycle change".into()) };
                old.lifecycle = Lifecycle::from_rule(rules::transition(old.lifecycle.rule(), change, true).ok_or("this lifecycle transition is not allowed")?);
                old.revision = old.revision.checked_add(1).ok_or("lifecycle revision exhausted")?;
            }
        }
        self.bump()?; Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PartitionProof { Target(Knowledge), Other(Different) }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PartitionItem { pub key: Key, pub proof: PartitionProof }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Partition { pub revision: u64, pub entries: Vec<PartitionItem> }

pub fn moderation_context(fleet: &Key, revision: u64, signed_action: &[u8], record: &Owned) -> Vec<u8> {
    let mut b = b"commonty complete moderation partition v1\0".to_vec();
    b.extend_from_slice(fleet); b.extend_from_slice(&revision.to_be_bytes()); b.extend_from_slice(&Sha256::digest(signed_action));
    b.extend_from_slice(&record.key); b.extend_from_slice(&record.revision.to_be_bytes()); b.extend_from_slice(&record.proof_digest); b
}

impl Book {
    pub fn ban(&mut self, fleet: &Key, target: &Key, signed_action: &[u8], partition: Option<&Partition>) -> Result<(), String> {
        let relevant: Vec<_> = self.records.values().filter(|r| matches!(r.lifecycle, Lifecycle::Active | Lifecycle::Paused)).collect();
        if relevant.is_empty() && partition.is_none() { return Ok(()); }
        let p = partition.ok_or("ban requires the current complete encrypted ownership partition")?;
        if !rules::partition_current(self.revision, p.revision, relevant.len(), p.entries.len(), relevant.iter().zip(&p.entries).all(|(r, p)| r.key == p.key)) {
            return Err("moderation registry changed or partition is incomplete; rescan before banning".into());
        }
        let target = ownership::account_point(fleet, target);
        let mut revoked = Vec::new();
        for (record, item) in relevant.iter().zip(&p.entries) {
            if record.key != item.key { return Err("moderation partition omits or duplicates an enrolled subject".into()); }
            let ctx = moderation_context(fleet, p.revision, signed_action, record);
            let epoch = self.epoch(record.context.admin_epoch)?;
            match &item.proof {
                PartitionProof::Target(proof) => {
                    ownership::verify_opening(&epoch.public, &record.ciphertext, &target, &ctx, proof).map_err(|_| "invalid targeted ownership opening")?;
                    revoked.push(hex::encode(record.key));
                }
                PartitionProof::Other(proof) => ownership::verify_different(&epoch.public, &record.ciphertext, &target, &ctx, proof).map_err(|_| "invalid non-target ownership proof")?,
            }
        }
        // Only after the whole partition verifies; an error changes nothing.
        for key in revoked {
            let record = self.records.get_mut(&key).ok_or("moderation registry changed")?;
            record.lifecycle = Lifecycle::from_rule(rules::ban(record.lifecycle.rule(), true));
            record.revision = record.revision.checked_add(1).ok_or("lifecycle revision exhausted")?;
        }
        self.bump()?; Ok(())
    }
}

#[derive(Deserialize)]
struct EpochRequest { epoch: Epoch, command: AdminCommand }
#[derive(Deserialize)]
struct AdminRead { command: AdminCommand, #[serde(default)] evidence: Option<Key> }
pub fn records_scope(fleet: &Key, evidence: Option<&Key>) -> Key {
    let mut h = Sha256::new(); h.update(b"commonty moderation read v1\0"); h.update(fleet);
    match evidence { Some(k) => { h.update([1]); h.update(k); }, None => h.update([0]) }
    h.finalize().into()
}

impl crate::service::Service {
    pub fn fleet_route(&mut self, route: &str, body: &[u8], now: u64, rng: &mut (impl CryptoRng + RngCore)) -> Result<Reply, String> {
        if body.len() > REQUEST_MAX { return Err("fleet request exceeds bounded capacity".into()); }
        let signer = self.access.attester.clone().ok_or("users authority signing key is unavailable")?;
        let state = self.state(); let count = self.len(); let owner = self.owner();
        let mut book = self.fleet.clone(); book.observe_names(count)?;
        let mut writes = Writes::default();
        let body = match route {
            "checkpoint" => {
                #[derive(Deserialize)] struct Ask { nonce: Key }
                let ask: Ask = serde_json::from_slice(body).map_err(|_| "invalid checkpoint challenge")?;
                let mut checkpoint = fleet::Checkpoint { fleet: owner, count, head: self.head(), issued_at: now,
                    expires_at: now.checked_add(fleet::FRESH_SECONDS).ok_or("clock overflow")?, nonce: ask.nonce, signature: String::new() };
                checkpoint.signature = hex::encode(signer.sign(&fleet::checkpoint_bytes(&checkpoint)).to_bytes());
                serde_json::to_value(checkpoint).map_err(|e| e.to_string())?
            }
            "challenge" => {
                let a: Action = serde_json::from_slice(body).map_err(|_| "invalid ownership action")?;
                serde_json::to_value(book.challenge(state, &owner, &a, &signer, now, rng)?).map_err(|e| e.to_string())?
            }
            "apply" => {
                let s: Submission = serde_json::from_slice(body).map_err(|_| "invalid ownership submission")?;
                book.submit(state, &owner, &s, &signer.verifying_key().to_bytes(), now, &mut writes)?;
                serde_json::json!({ "record": book.records[&hex::encode(s.action.subject)], "revision": book.revision })
            }
            "epoch" => {
                let e: EpochRequest = serde_json::from_slice(body).map_err(|_| "invalid admin epoch")?;
                self.permits(state, &e.command.account, &e.command.by, commonty_accounts_core::signin::Power::Grant).map_err(|e| e.message())?;
                book.install_epoch(state, &owner, e.epoch, &e.command, now)?;
                serde_json::json!({ "revision": book.revision })
            }
            "parameters" => {
                // Public epoch and current log position, never key grants.
                let e = book.active_epoch(state)?;
                serde_json::json!({ "epoch": e, "names_count": count, "revision": book.revision, "max_roster": ownership::MAX_ROSTER })
            }
            "authorize" => {
                let request: crate::authorization::Request = serde_json::from_slice(body).map_err(|_| "invalid owner authorization request")?;
                serde_json::to_value(book.authorize_owner(&owner, &request, &signer, now)?).map_err(|e| e.to_string())?
            }
            "box-authorize" => {
                let request: crate::authorization::BoxRequest = serde_json::from_slice(body).map_err(|_| "invalid box control admission")?;
                serde_json::to_value(book.authorize_box(&owner, &request, &signer, now)?).map_err(|e| e.to_string())?
            }
            "lifecycle" => {
                #[derive(Deserialize)] struct Ask { nonce: Key }
                let ask: Ask = serde_json::from_slice(body).map_err(|_| "invalid lifecycle challenge")?;
                serde_json::to_value(book.lifecycle(&owner, ask.nonce, &signer, now)?).map_err(|e| e.to_string())?
            }
            "records" => {
                let r: AdminRead = serde_json::from_slice(body).map_err(|_| "invalid admin read")?;
                self.permits(state, &r.command.account, &r.command.by, commonty_accounts_core::signin::Power::Grant).map_err(|e| e.message())?;
                fleet::verify_admin(state, &r.command, &owner, count, &records_scope(&owner, r.evidence.as_ref()), now, 0)?;
                match r.evidence {
                    Some(key) => {
                        let id = hex::encode(key);
                        if !book.records.contains_key(&id) { return Err("unknown ownership evidence".into()); }
                        let key = format!("{EVIDENCE}{id}");
                        match book.evidence.remove(&key) {
                            Some(Some(proof)) => serde_json::json!({ "proof": proof }),
                            Some(None) => return Err("enrollment evidence is unavailable".into()),
                            None => { let mut r = Reply::json(serde_json::Value::Null); r.need = vec![key]; return Ok(r); }
                        }
                    }
                    None => serde_json::json!({ "revision": book.revision, "records": book.records, "epochs": book.epochs, "next_sequence": book.admin_sequences.get(&hex::encode(r.command.account)).copied().unwrap_or(0).checked_add(1) }),
                }
            }
            _ => return Err("unknown fleet authority operation".into()),
        };
        if book.revision != self.fleet.revision { book.save(&mut writes)?; }
        self.fleet = book;
        Ok(Reply { writes, ..Reply::json(body) })
    }
}

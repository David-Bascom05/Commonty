//! Installed-client ownership credentials and moderation. Secret scalars never
//! travel to the users service; recipients receive context-bound sealed boxes.
use crate::{Speaker, Users};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use commonty_accounts_core::{log::Key, policy};
use commonty_accounts_worker::{admission::{self, Epoch, Grant, Owned, Partition, PartitionItem, PartitionProof}, fleet::{self, AdminCommand}, ownership::{self, Knowledge, Secret}, privacy, service::{check_log, State}, wire::{Act, Record, signed_bytes}};
use rand_core::OsRng;
use serde_json::json;
use zeroize::Zeroizing;

pub struct DevicePrivacy { pub signing: Secret, recipient: crypto_box::SecretKey }
#[derive(serde::Deserialize)]
pub struct Moderation {
    pub revision: u64,
    pub records: std::collections::BTreeMap<String, Owned>,
    pub epochs: Vec<Epoch>,
    pub next_sequence: u64,
}
pub struct VerifiedModeration(Moderation);
impl VerifiedModeration { pub fn registry(&self) -> &Moderation { &self.0 } }
impl DevicePrivacy {
    pub fn generate() -> Self { Self { signing: Secret::random(&mut OsRng), recipient: crypto_box::SecretKey::generate(&mut OsRng) } }
    pub fn protected_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new([self.signing.bytes().as_slice(), self.recipient.to_bytes().as_slice()].concat())
    }
    pub fn from_protected(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != 64 { return Err("invalid protected privacy credential".into()); }
        Ok(Self { signing: Secret::from_bytes(bytes[..32].try_into().map_err(|_| "privacy key")?).map_err(|_| "privacy scalar")?,
            recipient: crypto_box::SecretKey::from_bytes(bytes[32..].try_into().map_err(|_| "recipient key")?) })
    }
    pub fn recipient(&self) -> Key { self.recipient.public_key().to_bytes() }

    pub fn register(&self, users: &Users, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        let state = users.state()?;
        let old = state.privacy.iter().find(|c| c.way == by.public());
        if old.is_some_and(|c| c.account == *account && c.key == self.signing.public() && c.recipient == self.recipient()) { return Ok(()); }
        let seq = old.map_or(Some(1), |c| c.seq.checked_add(1)).ok_or("privacy credential sequence exhausted")?;
        let mut e = privacy::Entry { signer: *account, seq, key: self.signing.public(), recipient: self.recipient(), proof: Knowledge { challenge: [0; 32], response: [0; 32] } };
        e.proof = ownership::possess(&self.signing, &privacy::possession_bytes(&users.owner(), &e, &by.public()), &mut OsRng);
        users.submit(vec![users.signed(&Act::Privacy(e), by)], json!({}))?; Ok(())
    }

    pub fn open_epoch(&self, fleet: &Key, way: &Key, epoch: &Epoch) -> Result<Secret, String> {
        let grant = epoch.grants.iter().find(|g| g.way == *way && g.recipient == self.recipient()).ok_or("this admin device has no epoch grant yet")?;
        let sealed = B64.decode(&grant.sealed).map_err(|_| "invalid epoch grant")?;
        let plain = Zeroizing::new(self.recipient.unseal(&sealed).map_err(|_| "epoch grant cannot be opened")?);
        let prefix = grant_context(fleet, epoch.id, &epoch.public, way, &self.recipient());
        if plain.len() != prefix.len() + 32 || plain[..prefix.len()] != prefix { return Err("epoch grant belongs to another recipient, fleet or epoch".into()); }
        let secret = Secret::from_bytes(plain[prefix.len()..].try_into().map_err(|_| "epoch secret")?).map_err(|_| "invalid epoch secret")?;
        if secret.public() != epoch.public { return Err("epoch grant does not match the authorized public key".into()); }
        Ok(secret)
    }
}

fn grant_context(fleet: &Key, id: u64, public: &Key, way: &Key, recipient: &Key) -> Vec<u8> {
    let mut b = b"commonty protected admin epoch grant v1\0".to_vec();
    for k in [fleet, public, way, recipient] { b.extend_from_slice(k); } b.extend_from_slice(&id.to_be_bytes()); b
}

pub fn make_epoch(state: &State, fleet: &Key, id: u64) -> Result<(Epoch, Secret), String> {
    let secret = Secret::random(&mut OsRng);
    let mut recipients: Vec<_> = state.privacy.iter().filter(|c| state.current_admin(&c.account) && state.privacy_current(c)).collect();
    recipients.sort_by_key(|c| c.way);
    let mut grants = Vec::new();
    for c in recipients {
        let mut plain = Zeroizing::new(grant_context(fleet, id, &secret.public(), &c.way, &c.recipient));
        plain.extend_from_slice(&secret.bytes());
        let sealed = crypto_box::PublicKey::from_bytes(c.recipient).seal(&mut OsRng, &plain).map_err(|_| "invalid admin recipient key")?;
        grants.push(Grant { way: c.way, recipient: c.recipient, sealed: B64.encode(sealed) });
    }
    let mut epoch = Epoch { id, public: secret.public(), admin_set: admission::admin_set(state)?, grants,
        possession: Knowledge { challenge: [0; 32], response: [0; 32] }, authorization: None };
    epoch.possession = ownership::possess(&secret, &admission::epoch_scope(fleet, &epoch), &mut OsRng);
    Ok((epoch, secret))
}

pub fn command(fleet: Key, account: Key, by: &dyn Speaker, names_count: u64, sequence: u64, scope: Key, now: u64) -> Result<AdminCommand, String> {
    let mut c = AdminCommand { fleet, account, by: by.public(), names_count, sequence, issued_at: now,
        expires_at: now.checked_add(fleet::FRESH_SECONDS).ok_or("clock overflow")?, scope, signature: String::new() };
    c.signature = hex::encode(by.sign(&fleet::admin_bytes(&c))); Ok(c)
}

/// Verify the client-admin signature on the encryption key before encrypting.
/// A backend-supplied replacement Y must not make ownership readable there.
pub fn verify_epoch(fleet: &Key, admins: &[String], records: &[Record], epoch: &Epoch) -> Result<(), String> {
    let a = epoch.authorization.as_ref().ok_or("epoch has no client-admin authorization")?;
    let count = usize::try_from(a.names_count).map_err(|_| "epoch log position")?;
    if count > records.len() { return Err("epoch is ahead of the checked accounts log".into()); }
    let state = check_log(*fleet, admins, &records[..count]).map_err(|e| e.message())?;
    let scope = admission::epoch_scope(fleet, epoch);
    fleet::verify_admin(&state, a, fleet, a.names_count, &scope, a.issued_at, 0)?;
    if epoch.admin_set != admission::admin_set(&state)? { return Err("epoch recipient set does not match its signed accounts position".into()); }
    ownership::verify_possession(&epoch.public, &scope, &epoch.possession).map_err(|_| "invalid epoch possession".into())
}

/// The admin verifies enrollment evidence locally before trusting an opening;
/// the backend cannot frame an owner by merely replacing stored ciphertext.
pub fn verify_owned(fleet: &Key, admins: &[String], records: &[Record], epoch: &Epoch, record: &Owned, proof: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    verify_epoch(fleet, admins, records, epoch)?;
    let count = usize::try_from(record.context.roster_revision).map_err(|_| "roster position")?;
    if count > records.len() || record.context.fleet != *fleet || record.context.box_key != record.key || record.context.admin_epoch != epoch.id { return Err("ownership context differs from this record".into()); }
    let state = check_log(*fleet, admins, &records[..count]).map_err(|e| e.message())?;
    let roster = state.privacy_roster();
    if roster.is_empty() || roster.len() > ownership::MAX_ROSTER || proof.len() != (64 + 96 * roster.len()).div_ceil(3) * 4 { return Err("ownership evidence exceeds its roster-bound size".into()); }
    let bytes = B64.decode(proof).map_err(|_| "ownership evidence encoding")?;
    let decoded = ownership::Proof::from_bytes(&bytes, roster.len()).map_err(|_| "ownership evidence shape")?;
    if record.ciphertext != decoded.ciphertext || record.proof_digest != <Key>::from(Sha256::digest(&bytes)) { return Err("stored ownership evidence was changed".into()); }
    let signature = hex::decode(&record.signature).map_err(|_| "box signature encoding")?;
    let signature = <[u8; 64]>::try_from(signature.as_slice()).map_err(|_| "box signature length")?;
    if !commonty_accounts_worker::wire::ed_ok(&record.key, &admission::participation_bytes(&record.context, &bytes), &signature) { return Err("box did not sign this ownership evidence".into()); }
    ownership::verify(&record.context, &roster, &epoch.public, &decoded).map_err(|_| "stored ownership proof is invalid".into())
}

pub fn partition(fleet: &Key, revision: u64, signed_action: &[u8], target: &Key, records: &[Owned], secrets: &[(u64, Secret)]) -> Result<Partition, String> {
    let q = ownership::account_point(fleet, target);
    let mut relevant: Vec<_> = records.iter().filter(|r| matches!(r.lifecycle, admission::Lifecycle::Active | admission::Lifecycle::Paused)).collect();
    relevant.sort_by_key(|r| r.key);
    let mut entries = Vec::new();
    for record in relevant {
        let secret = &secrets.iter().find(|(id, _)| *id == record.context.admin_epoch).ok_or("missing historical moderation epoch key")?.1;
        let ctx = admission::moderation_context(fleet, revision, signed_action, record);
        let proof = if ownership::open(secret, &record.ciphertext).map_err(|_| "invalid moderation ciphertext")? == q {
            PartitionProof::Target(ownership::prove_opening(secret, &record.ciphertext, &ctx, &mut OsRng).map_err(|_| "cannot prove targeted ownership")?.1)
        } else {
            PartitionProof::Other(ownership::prove_different(secret, &record.ciphertext, &q, &ctx, &mut OsRng).map_err(|_| "cannot prove non-target ownership")?)
        };
        entries.push(PartitionItem { key: record.key, proof });
    }
    Ok(Partition { revision, entries })
}

impl Users {
    pub fn moderation(&self, account: &Key, by: &dyn Speaker) -> Result<Moderation, String> {
        self.state()?;
        let now = self.info()?["now"].as_u64().ok_or("users clock unavailable")?;
        let command = command(self.owner(), *account, by, self.records().len() as u64, 1, admission::records_scope(&self.owner(), None), now)?;
        serde_json::from_value(self.raw("POST", "/v1/fleet/records", &serde_json::to_vec(&json!({ "command": command })).map_err(|e| e.to_string())?)?).map_err(|_| "invalid moderation registry".into())
    }
    pub fn verify_moderation(&self, account: &Key, by: &dyn Speaker, moderation: Moderation) -> Result<VerifiedModeration, String> {
        let records = self.records();
        for record in moderation.records.values() {
            let now = self.info()?["now"].as_u64().ok_or("users clock unavailable")?;
            let command = command(self.owner(), *account, by, records.len() as u64, 1, admission::records_scope(&self.owner(), Some(&record.key)), now)?;
            let value = self.raw("POST", "/v1/fleet/records", &serde_json::to_vec(&json!({ "command": command, "evidence": record.key })).map_err(|e| e.to_string())?)?;
            let proof = value["proof"].as_str().ok_or("missing ownership evidence")?;
            let epoch = moderation.epochs.iter().find(|e| e.id == record.context.admin_epoch).ok_or("missing ownership epoch")?;
            verify_owned(&self.owner(), self.admins(), &records, epoch, record, proof)?;
        } Ok(VerifiedModeration(moderation))
    }
    pub fn install_epoch(&self, account: &Key, by: &dyn Speaker, epoch: Epoch, sequence: u64) -> Result<(), String> {
        self.state()?;
        let now = self.info()?["now"].as_u64().ok_or("users clock unavailable")?;
        let c = command(self.owner(), *account, by, self.records().len() as u64, sequence, admission::epoch_scope(&self.owner(), &epoch), now)?;
        self.raw("POST", "/v1/fleet/epoch", &serde_json::to_vec(&json!({ "epoch": epoch, "command": c })).map_err(|e| e.to_string())?)?; Ok(())
    }
    /// Returns local grouping only after checking the original enrollment
    /// evidence. The mapping is never uploaded or included in controller data.
    pub fn resolve_moderation(&self, moderation: &VerifiedModeration, secrets: &[(u64, Secret)]) -> Result<Vec<(Key, Key)>, String> {
        let state = self.state()?; let mut out = Vec::new();
        for record in moderation.0.records.values() {
            let secret = &secrets.iter().find(|(epoch, _)| *epoch == record.context.admin_epoch).ok_or("historical epoch key unavailable")?.1;
            let opened = ownership::open(secret, &record.ciphertext).map_err(|_| "invalid ownership ciphertext")?;
            let account = state.names.accounts.iter().find(|a| ownership::account_point(&self.owner(), &a.key) == opened).ok_or("verified owner is absent from account history")?;
            out.push((record.key, account.key));
        } Ok(out)
    }
    pub fn ban_with_partition(&self, account: &Key, by: &dyn Speaker, target: &Key, revision: u64, records: &[Owned], secrets: &[(u64, Secret)]) -> Result<(), String> {
        let state = self.state()?;
        let at = self.info()?["now"].as_u64().ok_or("users clock unavailable")?;
        let seq = policy::current(&state.policies, target).revision.checked_add(1).ok_or("policy revision exhausted")?;
        let act = Act::Policy(policy::Entry { signer: *account, target: *target, seq, change: policy::Change::Ban { at } });
        let proof = partition(&self.owner(), revision, &signed_bytes(&self.owner(), &act, &by.public()), target, records, secrets)?;
        self.submit(vec![self.signed(&act, by)], json!({ "moderation": proof }))?; Ok(())
    }
}

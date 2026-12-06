//! Cooperative enrollment over the controller relay. No account identity or
//! ownership claim is sent: the users authority checks the enrolled box key.
use commonty_control_agent::v2::{Config, Journal};
use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    enrollment::{Metadata, Registration},
    wire::{Envelope, digest},
};
use ed25519_dalek::{Signer, SigningKey};
use std::{fs, io::Read, path::Path, time::Duration};
fn client(
    config: &Config,
    operation: &str,
    nonce: String,
    payload: String,
    key: &SigningKey,
) -> Result<Envelope, String> {
    let now = super::now()?;
    let mut request = ClientRequest {
        subject: hex::encode(key.verifying_key().to_bytes()),
        nonce,
        expires: now.saturating_add(30),
        operation: operation.into(),
        payload,
        signature: String::new(),
    };
    request.signature = hex::encode(key.sign(&request.bytes(&config.fleet)?).to_bytes());
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut response = agent
        .post(format!("{}/v2/client", config.endpoint))
        .header("content-type", "application/json")
        .send(serde_json::to_vec(&request).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let reply: Envelope = serde_json::from_slice(
        &response
            .body_mut()
            .with_config()
            .limit(65536)
            .read_to_vec()
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    reply.verify(
        &config.controller_key,
        &config.fleet,
        &request.subject,
        super::now()?,
    )?;
    if reply.epoch != config.controller_epoch || reply.operation != "client-v2" {
        return Err("controller enrollment response scope".into());
    }
    Ok(reply)
}
/// Verify the actual running closure against a repository-signed descriptor
/// before announcing new installed capabilities or migrating a local journal.
pub fn refresh(
    config: &Config,
    journal: &mut Journal,
    path: &Path,
    key: &SigningKey,
) -> Result<(), String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut response = agent
        .get(format!(
            "{}/v2/installed/{}",
            config.endpoint, config.box_name
        ))
        .call()
        .map_err(|e| e.to_string())?;
    let signed: commonty_control_worker::releases::SignedRelease = serde_json::from_slice(
        &response
            .body_mut()
            .with_config()
            .limit(1100000)
            .read_to_vec()
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let contracts = fs::read("/etc/commonty-control/contracts.json").map_err(|e| e.to_string())?;
    let mut releases = journal.releases.clone();
    let admitted = releases.admit(
        &config.release_keys,
        &signed,
        &config.box_name,
        &contracts,
        super::now()?,
    )?;
    if fs::canonicalize("/run/current-system").map_err(|e| e.to_string())?
        != Path::new(&admitted.system)
    {
        return Err("published descriptor is not running system".into());
    }
    if admitted.capabilities.as_ref() != Some(&config.capabilities)
        || admitted.architecture.as_ref() != Some(&config.architecture)
    {
        return Err("signed installed metadata differs from OS configuration".into());
    }
    let descriptor = digest(signed.message.as_bytes());
    let next_digest = digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?);
    if journal.config_digest != next_digest {
        commonty_control_agent::v2::migrate(config, journal)?;
    }
    journal.releases = releases;
    commonty_control_agent::v2::save(path, journal)?;
    if journal.registered.as_ref() == Some(&descriptor) {
        return Ok(());
    }
    let endpoint = config
        .pair_endpoint
        .as_ref()
        .and_then(|s| s.strip_suffix("/v1/enroll"))
        .ok_or("dedicated per-box gateway is not installed")?
        .to_string();
    let capabilities = config.capabilities.clone();
    let metadata = Metadata {
        id: config.box_id,
        key: hex::encode(key.verifying_key().to_bytes()),
        epoch: config.box_epoch,
        box_name: config.box_name.clone(),
        endpoint,
        architecture: std::env::consts::ARCH.into(),
        capabilities,
        capacity: config.capacity.clone(),
        headroom: config.headroom.clone(),
        release_descriptor: descriptor.clone(),
    };
    let mut seed = [0; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut seed))
        .map_err(|e| e.to_string())?;
    #[derive(serde::Deserialize)]
    struct Fresh {
        challenge: Challenge,
        names_count: u64,
        registry_revision: u64,
    }
    let fresh: Fresh = serde_json::from_str(
        &client(
            config,
            "box-challenge",
            hex::encode(seed),
            "null".into(),
            key,
        )?
        .payload,
    )
    .map_err(|e| e.to_string())?;
    let now = super::now()?;
    let mut authority = commonty_accounts_worker::authorization::BoxRequest {
        subject: key.verifying_key().to_bytes(),
        scope: commonty_control_worker::authority::key(&metadata.scope()?)?,
        names_count: fresh.names_count,
        registry_revision: fresh.registry_revision,
        nonce: commonty_control_worker::authority::key(&fresh.challenge.nonce)?,
        issued_at: now,
        expires_at: fresh.challenge.expires.min(now.saturating_add(30)),
        signature: String::new(),
    };
    authority.signature = hex::encode(
        key.sign(&commonty_accounts_worker::authorization::box_request_bytes(
            &commonty_control_worker::authority::key(&config.fleet)?,
            &authority,
        ))
        .to_bytes(),
    );
    let reply = client(
        config,
        "box-register",
        fresh.challenge.nonce,
        serde_json::to_string(&Registration {
            metadata,
            authority,
        })
        .map_err(|e| e.to_string())?,
        key,
    )?;
    #[derive(serde::Deserialize)]
    struct Registered {
        box_id: u64,
        box_epoch: u64,
    }
    let result: Registered = serde_json::from_str(&reply.payload).map_err(|e| e.to_string())?;
    if result.box_id != config.box_id || result.box_epoch != config.box_epoch {
        return Err("registration scope mismatch".into());
    }
    journal.registered = Some(descriptor);
    commonty_control_agent::v2::save(path, journal)
}

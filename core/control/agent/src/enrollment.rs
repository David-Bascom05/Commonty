//! Joining the fleet and describing this box, over the box's own outward
//! connection to the control Worker (docs/design/os.md, Joining). A box that
//! has not joined asks for a code and shows it on its screen; a member adds it
//! from the app with the same code. No account is sent from here.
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
fn random() -> Result<String, String> {
    let mut seed = [0; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut seed))
        .map_err(|e| e.to_string())?;
    Ok(hex::encode(seed))
}
/// A challenge, then the operation under it.
fn call(config: &Config, operation: &str, payload: String, key: &SigningKey) -> Result<String, String> {
    let challenge: Challenge = serde_json::from_str(&client(config, "challenge", random()?, "null".into(), key)?.payload)
        .map_err(|e| e.to_string())?;
    Ok(client(config, operation, challenge.nonce, payload, key)?.payload)
}
/// Where the code to add this box is shown: the console's login screen
/// (os/services/control, issue.d) reads it.
pub const SCREEN: &str = "/run/commonty-control/pair.issue";
/// Where the CI executor reads this box's owner key (core/ci/executor, adapter.rs).
pub const CI_OWNER: &str = "/var/lib/commonty-ci-private/owner-key";
fn show(text: &str) {
    if let Err(e) = fs::write(SCREEN, text) {
        eprintln!("cannot show the code on the screen: {e}");
    }
}
/// Join if not joined yet, then check the running system against its signed
/// release and describe this box to the controller.
pub fn refresh(
    config: &Config,
    journal: &mut Journal,
    path: &Path,
    key: &SigningKey,
) -> Result<(), String> {
    #[derive(serde::Deserialize)]
    struct Status {
        joined: bool,
        #[serde(default)]
        known: bool,
        owner_key: Option<String>,
        lifecycle: Option<commonty_control_worker::fleet::Lifecycle>,
        joined_at: Option<u64>,
    }
    let status: Status = serde_json::from_str(&call(config, "pair-status", "null".into(), key)?).map_err(|e| e.to_string())?;
    // the box's owner, for CI: a private job's permit is signed with this
    // key; cleared when the box is not an active joined box
    let owner = match (&status.owner_key, status.lifecycle, status.joined_at) {
        (Some(k), Some(commonty_control_worker::fleet::Lifecycle::Active), Some(at)) => {
            serde_json::json!({ "key": k, "version": at }).to_string()
        }
        _ => String::new(),
    };
    if Path::new(CI_OWNER).parent().is_some_and(|d| d.is_dir()) {
        commonty_control_agent::save_value(Path::new(CI_OWNER), &serde_json::from_str::<serde_json::Value>(&owner).unwrap_or(serde_json::Value::Null))?;
    }
    if !status.joined && !status.known {
        #[derive(serde::Deserialize)]
        struct Code {
            code: String,
        }
        let code: Code = serde_json::from_str(&call(config, "pair-code", "null".into(), key)?).map_err(|e| e.to_string())?;
        show(&format!(
            "To add this box, open the Commonty app: Settings, Add a box.\nThe code: {} {}\n\n",
            &code.code[..4.min(code.code.len())],
            &code.code[4.min(code.code.len())..]
        ));
        return Err("waiting to be added with the code on the screen".into());
    }
    show(if status.joined { "This box is in the fleet.\n\n" } else { "" });
    let mut request = ClientRequest {
        subject: hex::encode(key.verifying_key().to_bytes()),
        nonce: random()?,
        expires: super::now()?.saturating_add(30),
        operation: "installed".into(),
        payload: serde_json::to_string(&config.box_name).map_err(|e| e.to_string())?,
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
    // a pinned box is in the controller's own inventory: nothing to register
    if !status.joined || journal.registered.as_ref() == Some(&descriptor) {
        return Ok(());
    }
    let metadata = Metadata {
        id: config.box_id,
        key: hex::encode(key.verifying_key().to_bytes()),
        epoch: config.box_epoch,
        box_name: config.box_name.clone(),
        endpoint: config.service_origin.clone(),
        architecture: std::env::consts::ARCH.into(),
        capabilities: config.capabilities.clone(),
        capacity: config.capacity.clone(),
        headroom: config.headroom.clone(),
        release_descriptor: descriptor.clone(),
    };
    #[derive(serde::Deserialize)]
    struct Registered {
        box_id: u64,
        box_epoch: u64,
    }
    let result: Registered = serde_json::from_str(&call(
        config,
        "box-register",
        serde_json::to_string(&Registration { metadata }).map_err(|e| e.to_string())?,
        key,
    )?)
    .map_err(|e| e.to_string())?;
    if result.box_id != config.box_id || result.box_epoch != config.box_epoch {
        return Err("registration scope mismatch".into());
    }
    journal.registered = Some(descriptor);
    commonty_control_agent::v2::save(path, journal)
}

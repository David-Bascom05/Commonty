//! Joining the fleet and describing this box, over the box's own outward
//! connection to the control Worker (docs/design/os.md, Joining). A box that
//! has not joined asks for a code and shows it on its screen; a member adds it
//! from the app with the same code. No account is sent from here.
use commonty_control_agent::v2::{Config, Journal};
use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    deployment::InstalledRelease,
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
/// What the CI executor reads: the owner's key while the box is an active
/// joined box, with when the controller said so (adapter.rs, OWNER_FRESH).
pub fn owner_record(status: &Status, box_epoch: u64, now: u64) -> serde_json::Value {
    match (&status.owner_key, status.lifecycle, status.joined_at) {
        (Some(k), Some(commonty_control_worker::fleet::Lifecycle::Active), Some(version)) => {
            serde_json::json!({ "key": k, "version": version, "box_epoch": box_epoch, "at": now })
        }
        _ => serde_json::Value::Null,
    }
}
fn write_owner(record: &serde_json::Value) -> Result<(), String> {
    if Path::new(CI_OWNER).parent().is_some_and(|d| d.is_dir()) {
        commonty_control_agent::save_value(Path::new(CI_OWNER), record)?;
    }
    Ok(())
}
/// Asks the controller about this box again and rewrites the owner's key
/// for CI: every few minutes while connected, so leaving or a new owner
/// reaches the executor without a reconnect.
pub fn refresh_owner(config: &Config, journal: &mut Journal, key: &SigningKey) -> Result<(), String> {
    write_owner(&serde_json::Value::Null)?;
    let status: Status = serde_json::from_str(&call(config, "pair-status", "null".into(), key)?).map_err(|e| e.to_string())?;
    write_owner(&pinned(journal, &status, config.box_epoch, super::now()?))
}

/// The owner record, if the owner is the one this box was added by: a new
/// owner key is taken only after the box has been seen not joined (it left
/// and was added again), never swapped under a joined box.
pub fn pinned(journal: &mut Journal, status: &Status, box_epoch: u64, now: u64) -> serde_json::Value {
    if !status.joined {
        journal.left = true;
        return serde_json::Value::Null;
    }
    let record = owner_record(status, box_epoch, now);
    let seen = (|| Some((record["key"].as_str()?.to_string(), record["version"].as_u64()?)))();
    let Some(seen) = seen else { return serde_json::Value::Null };
    if journal.owner.is_none() || journal.left || journal.owner.as_ref() == Some(&seen) {
        journal.owner = Some(seen);
        journal.left = false;
        record
    } else {
        eprintln!("the controller names another owner for this box; refusing it");
        serde_json::Value::Null
    }
}
#[derive(serde::Deserialize)]
pub struct Status {
    joined: bool,
    #[serde(default)]
    known: bool,
    owner_key: Option<String>,
    lifecycle: Option<commonty_control_worker::fleet::Lifecycle>,
    joined_at: Option<u64>,
}

/// Join if not joined yet, then check the running system against its signed
/// release and describe this box to the controller.
pub fn refresh(
    config: &Config,
    journal: &mut Journal,
    path: &Path,
    key: &SigningKey,
) -> Result<(), String> {
    // the owner's key for CI is cleared first: it stands only on a fresh
    // answer that the box is an active joined box
    write_owner(&serde_json::Value::Null)?;
    let status: Status = serde_json::from_str(&call(config, "pair-status", "null".into(), key)?).map_err(|e| e.to_string())?;
    write_owner(&pinned(journal, &status, config.box_epoch, super::now()?))?;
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
    let installed = local_release()?;
    let contracts = installed.contracts.as_bytes();
    let mut releases = journal.releases.clone();
    let admitted = releases.admit(
        &config.release_keys,
        &installed.signed,
        &config.box_name,
        contracts,
        super::now()?,
    )?;
    if fs::canonicalize("/run/current-system").map_err(|e| e.to_string())?
        != Path::new(&admitted.system)
    {
        return Err("the newest release this box took is not the system it runs yet".into());
    }
    if admitted.capabilities.as_ref() != Some(&config.capabilities)
        || admitted.architecture.as_ref() != Some(&config.architecture)
    {
        return Err("signed installed metadata differs from OS configuration".into());
    }
    let descriptor = digest(installed.signed.message.as_bytes());
    let next_digest = digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?);
    if journal.config_digest != next_digest {
        commonty_control_agent::v2::migrate(config, journal)?;
    }
    journal.releases = releases;
    commonty_control_agent::v2::save(path, journal)?;
    if journal.registered.as_ref() == Some(&descriptor) {
        return Ok(());
    }
    if status.joined {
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
            serde_json::to_string(&Registration { metadata, release: Some(installed) })
                .map_err(|e| e.to_string())?,
            key,
        )?)
        .map_err(|e| e.to_string())?;
        if result.box_id != config.box_id || result.box_epoch != config.box_epoch {
            return Err("registration scope mismatch".into());
        }
    } else {
        // a box in the controller's pinned inventory: it says which signed
        // release it runs
        #[derive(serde::Deserialize)]
        struct Taken {
            box_id: u64,
            release_descriptor: String,
        }
        let taken: Taken = serde_json::from_str(&call(
            config,
            "box-release",
            serde_json::to_string(&installed).map_err(|e| e.to_string())?,
            key,
        )?)
        .map_err(|e| e.to_string())?;
        if taken.box_id != config.box_id || taken.release_descriptor != descriptor {
            return Err("release scope mismatch".into());
        }
    }
    journal.registered = Some(descriptor);
    commonty_control_agent::v2::save(path, journal)
}

/// Where the updater keeps the newest release this box took, as it came: the
/// file and its signature (core/cli/src/bin/commonty-agent.rs, newest)
pub const NEWEST: &str = "/var/lib/commonty/update/newest.json";

/// The signed release the box took, with the contracts its running system
/// carries; checked against the running system by the caller
pub fn local_release() -> Result<InstalledRelease, String> {
    let message = fs::read_to_string(NEWEST).map_err(|e| format!("{NEWEST}: {e}"))?;
    let signature =
        fs::read_to_string(format!("{NEWEST}.sig")).map_err(|e| format!("{NEWEST}.sig: {e}"))?;
    let contracts = fs::read_to_string("/etc/commonty-control/contracts.json").map_err(|e| e.to_string())?;
    Ok(InstalledRelease {
        signed: commonty_control_worker::releases::SignedRelease { message, signature },
        contracts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn status(owner: Option<&str>, lifecycle: Option<commonty_control_worker::fleet::Lifecycle>) -> Status {
        Status { joined: owner.is_some(), known: false, owner_key: owner.map(Into::into), lifecycle, joined_at: owner.map(|_| 7) }
    }
    #[test]
    fn the_owner_key_stands_only_while_the_box_is_an_active_joined_box() {
        use commonty_control_worker::fleet::Lifecycle;
        let joined = owner_record(&status(Some("aa"), Some(Lifecycle::Active)), 1, 100);
        assert_eq!(joined["key"], "aa");
        assert_eq!(joined["at"], 100);
        // paused, retired, removed (a ban) or no longer joined: no owner
        for l in [Lifecycle::Paused, Lifecycle::Retired, Lifecycle::Removed] {
            assert!(owner_record(&status(Some("aa"), Some(l)), 1, 100).is_null());
        }
        assert!(owner_record(&status(None, None), 1, 100).is_null());
        // a new owner: the new key, its own version
        let next = owner_record(&Status { joined_at: Some(9), ..status(Some("bb"), Some(Lifecycle::Active)) }, 1, 200);
        assert_eq!((next["key"].as_str(), next["version"].as_u64()), (Some("bb"), Some(9)));
    }
    #[test]
    fn a_joined_box_keeps_the_owner_it_was_added_by() {
        use commonty_control_worker::fleet::Lifecycle;
        let mut journal = Journal::default();
        let first = status(Some("aa"), Some(Lifecycle::Active));
        assert_eq!(pinned(&mut journal, &first, 1, 100)["key"], "aa");
        // the controller names another owner while the box stays joined: refused
        let other = Status { joined_at: Some(8), ..status(Some("bb"), Some(Lifecycle::Active)) };
        assert!(pinned(&mut journal, &other, 1, 101).is_null());
        assert_eq!(pinned(&mut journal, &first, 1, 102)["key"], "aa");
        // the box leaves and is added again: the new owner is taken
        assert!(pinned(&mut journal, &status(None, None), 1, 103).is_null());
        assert_eq!(pinned(&mut journal, &other, 1, 104)["key"], "bb");
    }
}

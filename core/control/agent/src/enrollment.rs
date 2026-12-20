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
pub fn call(config: &Config, operation: &str, payload: String, key: &SigningKey) -> Result<String, String> {
    let challenge: Challenge = serde_json::from_str(&client(config, "challenge", random()?, "null".into(), key)?.payload)
        .map_err(|e| e.to_string())?;
    Ok(client(config, operation, challenge.nonce, payload, key)?.payload)
}
/// The claim ticket and its secret the install stick carried (commonty
/// install puts it here, root's alone, 0600; removed once the box is claimed)
pub const TICKET: &str = "/var/lib/commonty-claim/ticket.json";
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

/// Where the CI executor reads this box's own key, its target for jobs
/// (core/ci/executor, adapter.rs, load_config): beside the ready images,
/// readable by the CI user its attempts run as
pub const CI_INSTALLED: &str = "/var/lib/commonty-ci-installed";
pub const CI_TARGET: &str = "/var/lib/commonty-ci-installed/target-key";

pub fn write_target(key: &SigningKey) {
    if Path::new(CI_TARGET).parent().is_some_and(|d| d.is_dir()) {
        let _ = fs::write(CI_TARGET, hex::encode(key.verifying_key().to_bytes()));
    }
}
/// Asks the controller about this box again and rewrites the owner's key
/// for CI: every few minutes while connected, so leaving or a new owner
/// reaches the executor without a reconnect.
/// The owner's record refreshed; what it says of this box now, for the
/// owner's devices (commonty_control_agent::feed::owner_state), and the
/// owner's space when its device sealed it to this box at joining
pub fn refresh_owner(config: &Config, journal: &mut Journal, key: &SigningKey) -> Result<(&'static str, Option<String>), String> {
    write_target(key);
    write_owner(&serde_json::Value::Null)?;
    let status: Status = serde_json::from_str(&call(config, "pair-status", "null".into(), key)?).map_err(|e| e.to_string())?;
    // the screen follows: a box someone claimed no longer shows its code
    if status.joined {
        show("This box is in the fleet.\n\n");
    }
    let record = pinned(journal, &status, config.box_epoch, super::now()?);
    write_owner(&record)?;
    let space = match (&status.to_box, &status.record_digest, &record) {
        (Some(t), Some(d), r) if !r.is_null() => commonty_control_agent::feed::sealed_space(t, d, &config.fleet, key)
            .map_err(|e| eprintln!("the owner's copy not taken: {e}"))
            .ok(),
        _ => None,
    };
    Ok((commonty_control_agent::feed::owner_state(status.joined && !journal.left, !record.is_null()), space))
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
    #[serde(default)]
    pinned: bool,
    owner_key: Option<String>,
    lifecycle: Option<commonty_control_worker::fleet::Lifecycle>,
    joined_at: Option<u64>,
    #[serde(default)]
    to_box: Option<String>,
    #[serde(default)]
    record_digest: Option<String>,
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
    // a box not added to anyone's account shows its code on its screen:
    // a pinned one goes on working meanwhile, so its owner can add it later
    // without reinstalling it
    if !status.joined {
        // a box installed from a stick its owner's app signed offers that
        // claim ticket: the app completes it, no code needed (ticket.rs)
        let offered = match fs::read_to_string(TICKET) {
            Ok(ticket) => match call(config, "ticket-offer", ticket.trim().to_string(), key) {
                Ok(_) => true,
                Err(e) => {
                    eprintln!("claim ticket not taken: {e}");
                    false
                }
            },
            Err(_) => false,
        };
        #[derive(serde::Deserialize)]
        struct Code {
            code: String,
        }
        if offered {
            show("Waiting for the Commonty app that made this stick to finish adding this box.\nOpen it and unlock it.\n\n");
            if !status.known {
                return Err("waiting for the app that made the stick".into());
            }
        }
        if offered {
            // the code stays a fallback only for boxes without a ticket
        } else { match call(config, "pair-code", "null".into(), key)
            .and_then(|c| serde_json::from_str::<Code>(&c).map_err(|e| e.to_string()))
        {
            Ok(code) => show(&format!(
                "To add this box, open the Commonty app: Settings, Add a box.\nThe code: {} {}\n\n",
                &code.code[..4.min(code.code.len())],
                &code.code[4.min(code.code.len())..]
            )),
            Err(e) if status.known => eprintln!("no code to show: {e}"),
            Err(e) => return Err(e),
        } }
        if !status.known {
            return Err("waiting to be added with the code on the screen".into());
        }
    } else {
        // the claim ticket is spent once the box is someone's: gone from the box
        if Path::new(TICKET).exists() {
            if let Err(e) = fs::remove_file(TICKET) {
                eprintln!("the spent claim ticket stays: {e}");
            }
        }
        show("This box is in the fleet.\n\n");
        if !status.pinned {
            tunnel(config, path, key)?;
        }
    }
    let installed = local_release()?;
    let contracts = installed.contracts.as_bytes();
    let mut releases = journal.releases.clone();
    let admitted = releases.admit_with(
        &config.release_keys,
        config.provenance.as_ref(),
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
            endpoint: if status.pinned {
                config.service_origin.clone()
            } else {
                format!("https://box-{}.{}", &hex::encode(key.verifying_key().to_bytes())[..20], config.service_domain)
            },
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

/// This box's own tunnel, made by the controller the first time (box-tunnel):
/// its token kept beside the journal, and the tunnel's unit started with it
pub fn tunnel(config: &Config, journal: &Path, key: &SigningKey) -> Result<(), String> {
    let file = journal.with_file_name("tunnel-token");
    if file.exists() {
        return Ok(());
    }
    #[derive(serde::Deserialize)]
    struct Made {
        host: String,
        token: String,
    }
    let made: Made = serde_json::from_str(&call(config, "box-tunnel", "null".into(), key)?).map_err(|e| e.to_string())?;
    if made.token.is_empty() || made.token.len() > 4096 || made.token.chars().any(|c| c.is_whitespace()) {
        return Err("the controller's tunnel token does not read".into());
    }
    // the agent's umask keeps it to root alone
    let tmp = file.with_extension("new");
    fs::write(&tmp, made.token.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &file).map_err(|e| e.to_string())?;
    eprintln!("this box's tunnel is made: {}", made.host);
    let status = std::process::Command::new("systemctl")
        .args(["restart", "commonty-control-tunnel.service"])
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("the tunnel's unit did not start".into());
    }
    Ok(())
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
    // its build provenance, kept beside it when CI's key signed it
    let provenance = match fs::read_to_string(format!("{NEWEST}.sigstore.json")) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{NEWEST}.sigstore.json: {e}")),
    };
    Ok(InstalledRelease {
        signed: commonty_control_worker::releases::SignedRelease { message, signature, provenance },
        contracts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn status(owner: Option<&str>, lifecycle: Option<commonty_control_worker::fleet::Lifecycle>) -> Status {
        Status { joined: owner.is_some(), known: false, pinned: false, owner_key: owner.map(Into::into), lifecycle, joined_at: owner.map(|_| 7), to_box: None, record_digest: None }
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

use commonty_control_agent::v2::{self, Config, Driver, ExecutionState, Journal, Observation};
use commonty_control_worker::{
    contracts::Adapter,
    protocol::{AttemptResult, JobAssignment},
    wire::{Envelope, MAX_WIRE},
};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use tungstenite::{Message, client::IntoClientRequest};
struct Installed;
impl Driver for Installed {
    fn service(&mut self, adapter: Adapter, running: bool) -> Result<(), String> {
        let unit = match adapter {
            Adapter::PublicGit => "commonty-git.service",
            Adapter::Storage => "commonty-storage.service",
            Adapter::SealedMail => "commonty-mail.service",
            Adapter::Ci => return Err("CI must use exact attempt adapter".into()),
        };
        // Storage and mail are essential: they start at boot and scheduling
        // never stops them (storage owns retention, repair and downloads;
        // mail holds what the Worker hands over). Placement only adds copies.
        if !running && matches!(adapter, Adapter::Storage | Adapter::SealedMail) {
            return Ok(());
        }
        let status = Command::new("systemctl")
            .args([if running { "start" } else { "stop" }, unit])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("installed service transition failed".into())
        }
    }
    fn job(&mut self, assignment: &JobAssignment, action: &str) -> Result<Observation, String> {
        #[derive(serde::Deserialize)]
        struct Answer {
            job: String,
            assignment: u64,
            attempt: u64,
            generation: u64,
            state: ExecutionState,
            candidate: Option<AttemptResult>,
        }
        let mut child = Command::new("/run/current-system/sw/bin/commonty-ci-executor")
            .arg("reconcile")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| e.to_string())?;
        let body=serde_json::to_vec(&serde_json::json!({"assignment":assignment,"subject":assignment.subject,"action":action})).map_err(|e|e.to_string())?;
        child
            .stdin
            .take()
            .ok_or("executor stdin absent")?
            .write_all(&body)
            .map_err(|e| e.to_string())?;
        let mut output = Vec::new();
        child
            .stdout
            .take()
            .ok_or("executor stdout absent")?
            .take((MAX_WIRE + 1) as u64)
            .read_to_end(&mut output)
            .map_err(|e| e.to_string())?;
        if output.len() > MAX_WIRE {
            let _ = child.kill();
            let _ = child.wait();
            return Err("executor response bounds".into());
        }
        if !child.wait().map_err(|e| e.to_string())?.success() {
            return Err("executor reconciliation failed".into());
        }
        let answer: Answer = serde_json::from_slice(&output).map_err(|e| e.to_string())?;
        if answer.job != assignment.job
            || answer.assignment != assignment.id
            || answer.attempt != assignment.attempt
            || answer.generation != assignment.generation
        {
            return Err("executor response identity or state".into());
        }
        Ok(Observation {
            state: answer.state,
            candidate: answer.candidate,
        })
    }
}
fn receive(config: &Config, journal: &mut Journal, path: &Path, text: &str) -> Result<(), String> {
    if text.len() > MAX_WIRE {
        return Err("controller reply bounds".into());
    }
    let reply: Envelope = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let plan: commonty_control_worker::engine::BoxPlan =
        serde_json::from_str(&reply.payload).map_err(|e| e.to_string())?;
    // Verify the descriptor's repository signature and actual running store
    // path; no OS image tries to embed its own closure hash in its config.
    if !commonty_control_worker::protocol::reference(&plan.release_descriptor) {
        return Err("missing signed release descriptor".into());
    }
    let cached = journal
        .releases
        .admitted
        .get(&config.box_name)
        .is_some_and(|r| {
            commonty_control_worker::wire::digest(r.signed.message.as_bytes())
                == plan.release_descriptor
        });
    if !cached {
        let client = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .new_agent();
        let mut response = client
            .get(format!(
                "{}/v2/releases/{}",
                config.endpoint, plan.release_descriptor
            ))
            .call()
            .map_err(|e| e.to_string())?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(1100000)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        let signed: commonty_control_worker::releases::SignedRelease =
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if commonty_control_worker::wire::digest(signed.message.as_bytes())
            != plan.release_descriptor
        {
            return Err("release descriptor digest mismatch".into());
        }
        let contracts =
            fs::read("/etc/commonty-control/contracts.json").map_err(|e| e.to_string())?;
        journal.releases.admit(
            &config.release_keys,
            &signed,
            &config.box_name,
            &contracts,
            super::now()?,
        )?;
    }
    let installed = journal
        .releases
        .admitted
        .get(&config.box_name)
        .ok_or("installed descriptor absent")?;
    if fs::canonicalize("/run/current-system").map_err(|e| e.to_string())?
        != Path::new(&installed.system)
    {
        return Err("descriptor does not name running system".into());
    }
    v2::receive(config, journal, &reply, super::now()?)?;
    v2::save(path, journal)?;
    v2::apply(config, journal, &mut Installed)?;
    v2::save(path, journal)
}
fn connect(
    config: &Config,
    journal: &mut Journal,
    path: &Path,
    key: &ed25519_dalek::SigningKey,
) -> Result<(), String> {
    // Reconnect gets a fresh sequence. Every consequential report member is
    // idempotent by assignment/event identity, including lost acknowledgements.
    journal.pending = None;
    let req = v2::report(config, journal, super::now()?, key)?;
    v2::save(path, journal)?;
    let endpoint = config.endpoint.replacen("https://", "wss://", 1) + "/v2/connect";
    let mut handshake = endpoint.into_client_request().map_err(|e| e.to_string())?;
    handshake.headers_mut().insert(
        "x-commonty-auth",
        serde_json::to_string(&req)
            .map_err(|e| e.to_string())?
            .parse()
            .map_err(|_| "handshake header")?,
    );
    let mut owner_checked = super::now()?;
    let limits = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_WIRE))
        .max_frame_size(Some(MAX_WIRE));
    let (mut socket, _) = tungstenite::client::connect_with_config(handshake, Some(limits), 3)
        .map_err(|e| e.to_string())?;
    match socket.get_mut() {
        tungstenite::stream::MaybeTlsStream::Plain(s) => s
            .set_read_timeout(Some(Duration::from_secs(30)))
            .map_err(|e| e.to_string())?,
        tungstenite::stream::MaybeTlsStream::Rustls(s) => s
            .sock
            .set_read_timeout(Some(Duration::from_secs(30)))
            .map_err(|e| e.to_string())?,
        _ => return Err("unsupported transport".into()),
    };
    loop {
        match socket.read() {
            Ok(Message::Text(text)) if text == "alive-v2" => {
                journal.pending = None;
                v2::save(path, journal)?;
                continue;
            }
            Ok(Message::Text(text)) if text == "report-v2" => {}
            Ok(Message::Text(text)) => {
                receive(config, journal, path, &text)?;
                continue;
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            Ok(Message::Close(_)) => return Err("controller closed connection".into()),
            Ok(_) => return Err("unexpected controller frame".into()),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
        // the owner's key for CI, from a fresh answer every few minutes
        if super::now()? >= owner_checked.saturating_add(300) {
            owner_checked = super::now()?;
            if let Err(e) = super::enrollment::refresh_owner(config, journal, key) {
                eprintln!("owner refresh: {e}");
            }
        }
        // Status/ensure is idempotent across controller outages and agent restarts.
        v2::apply(config, journal, &mut Installed)?;
        v2::save(path, journal)?;
        let req = v2::report(config, journal, super::now()?, key)?;
        v2::save(path, journal)?;
        socket
            .send(Message::Text(
                serde_json::to_string(&req)
                    .map_err(|e| e.to_string())?
                    .into(),
            ))
            .map_err(|e| e.to_string())?;
    }
}
pub fn run(args: &[String]) -> Result<(), String> {
    let config: Config = serde_json::from_slice(&fs::read(&args[2]).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    config.validate()?;
    let path = Path::new(&args[3]);
    if args[1] == "init" {
        if path.exists() {
            return Err("journal already exists".into());
        }
        return v2::save(path, &config.initialize()?);
    }
    if args[1] != "run" {
        return Err("unknown command".into());
    }
    let seed = commonty_control_worker::authority::key(
        fs::read_to_string(&args[4])
            .map_err(|e| e.to_string())?
            .trim(),
    )?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    let mut backoff = 1_u64;
    loop {
        let mut journal: Journal = serde_json::from_slice(&fs::read(path).map_err(|e| {
            format!("durable journal unavailable; authenticated recovery required: {e}")
        })?)
        .map_err(|e| e.to_string())?;
        let changed = journal.config_digest != config.initialize()?.config_digest;
        let refresh = super::enrollment::refresh(&config, &mut journal, path, &key);
        if changed {
            refresh?;
        } else if let Err(error) = refresh {
            eprintln!("box registration refresh: {error}");
        }
        v2::save(path, &journal)?;
        v2::apply(&config, &mut journal, &mut Installed)?;
        v2::save(path, &journal)?;
        if let Err(e) = connect(&config, &mut journal, path, &key) {
            eprintln!("control reconnect: {e}")
        }
        // Stable per-box jitter prevents a fleet-wide reconnect surge. Existing
        // processes run independently of this loop and this network connection.
        let jitter = (config
            .box_id
            .wrapping_mul(17)
            .wrapping_add(journal.sequence))
            % 11;
        std::thread::sleep(Duration::from_secs(backoff + jitter));
        backoff = backoff.saturating_mul(2).min(60);
    }
}

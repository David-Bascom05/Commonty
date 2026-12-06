use commonty_control_agent::{Config, GitService, Journal, apply, save, verify_plan};
use commonty_control_worker::{
    service::Report,
    wire::{Envelope, MAX_WIRE, digest},
};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
struct Systemd;
impl GitService for Systemd {
    fn ensure_running(&mut self) -> Result<(), String> {
        unit("start")
    }
    fn ensure_stopped(&mut self) -> Result<(), String> {
        unit("stop")
    }
}
fn unit(action: &str) -> Result<(), String> {
    let status = Command::new("systemctl")
        .args([action, "commonty-git.service"])
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("git service transition failed".into())
    }
}
fn now() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|e| e.to_string())
}
fn cycle(
    config: &Config,
    journal: &mut Journal,
    path: &Path,
    key: &ed25519_dalek::SigningKey,
) -> Result<(), String> {
    if journal.config_digest != digest(&serde_json::to_vec(config).map_err(|e| e.to_string())?) {
        return Err("installed config changed; authenticated journal migration required".into());
    }
    let time = now()?;
    // Recover an interrupted apply before acknowledging it. During outage this
    // only reapplies the last durable authorized plan; no timeout stops work.
    if journal.desired.is_some() {
        // A previous rename may have succeeded while directory fsync failed.
        // Re-establish durability before executing even a recovered plan.
        save(path, journal)?;
        apply(journal, &mut Systemd)?;
        save(path, journal)?;
    }
    if journal
        .pending_request
        .as_ref()
        .is_none_or(|r| r.expires < time)
    {
        journal.sequence =
            commonty_control_core::successor(journal.sequence).ok_or("sequence exhausted")?;
        let report = Report {
            release: config.release.clone(),
            ready: true,
            applied: journal.applied.clone(),
            stopped: journal.stopped.clone(),
        };
        journal.pending_request = Some(
            Envelope {
                fleet: config.fleet.clone(),
                audience: "controller".into(),
                sender: config.box_id,
                epoch: config.box_epoch,
                sequence: journal.sequence,
                expires: time.saturating_add(90),
                operation: "report".into(),
                payload: serde_json::to_string(&report).map_err(|e| e.to_string())?,
                signature: String::new(),
            }
            .sign(key)?,
        );
        save(path, journal)?;
    }
    let body = serde_json::to_vec(journal.pending_request.as_ref().ok_or("request missing")?)
        .map_err(|e| e.to_string())?;
    let client = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut response = client
        .post(&config.endpoint)
        .header("content-type", "application/json")
        .send(&body)
        .map_err(|e| e.to_string())?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_WIRE as u64)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    let envelope: Envelope = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let plan = verify_plan(config, journal, &envelope, now()?)?;
    journal.high_water = plan.generation;
    journal.plan_digest = digest(envelope.payload.as_bytes());
    journal.owns_git |= !plan.assignments.is_empty();
    journal.desired = Some(plan);
    journal.pending_request = None;
    // High-water and intended operation survive before starting/stopping units.
    save(path, journal)?;
    apply(journal, &mut Systemd)?;
    save(path, journal)
}
fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        return Err("usage: commonty-control-agent run|init CONFIG JOURNAL KEY_FILE".into());
    }
    let raw = fs::read(&args[2]).map_err(|e| e.to_string())?;
    if serde_json::from_slice::<serde_json::Value>(&raw)
        .map_err(|e| e.to_string())?
        .get("schema")
        .and_then(|v| v.as_u64())
        == Some(2)
    {
        return v2runtime::run(&args);
    }
    let config: Config = serde_json::from_slice(&fs::read(&args[2]).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if !config.endpoint.starts_with("https://") {
        return Err("HTTPS endpoint required".into());
    }
    let path = Path::new(&args[3]);
    if args[1] == "init" {
        if path.exists() {
            return Err("journal already exists".into());
        }
        return save(
            path,
            &Journal {
                config_digest: digest(&serde_json::to_vec(&config).map_err(|e| e.to_string())?),
                ..Journal::default()
            },
        );
    }
    if args[1] != "run" {
        return Err("unknown command".into());
    }
    let seed: [u8; 32] = hex::decode(
        fs::read_to_string(&args[4])
            .map_err(|e| e.to_string())?
            .trim(),
    )
    .map_err(|e| e.to_string())?
    .try_into()
    .map_err(|_| "key length")?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    let mut journal: Journal = serde_json::from_slice(
        &fs::read(path)
            .map_err(|e| format!("journal unavailable; authenticated recovery required: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    loop {
        if let Err(error) = cycle(&config, &mut journal, path, &key) {
            eprintln!("control unavailable: {error}");
            journal = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

mod v2runtime;

mod pair_server;

mod enrollment;

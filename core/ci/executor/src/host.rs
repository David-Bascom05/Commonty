//! Linux installed execution host. Lifecycle is owned by the per-attempt unit,
//! independent of the controller connection or agent service's lifetime.
use crate::{
    adapter::{self, Config},
    atomic_write, guest, AttemptStore, AuthorizedInput, State,
};
use commonty_ci_client::start::Evidence;
use commonty_control_worker::protocol::{reference, JobAssignment};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub reference: String,
    pub name: String,
    pub value: String,
}
impl Drop for Material {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub evidence: Evidence,
    /// Exact encrypted blob length before optional block-device zero padding.
    pub source_length: u64,
    pub source_key: [u8; 32],
    pub output_key: [u8; 32],
    pub secrets: Vec<Material>,
}
impl Drop for Stage {
    fn drop(&mut self) {
        self.source_key.zeroize();
        self.output_key.zeroize();
    }
}

struct Machine(Child);
impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Ephemeral {
    paths: Vec<PathBuf>,
}
impl Drop for Ephemeral {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = fs::remove_file(path);
        }
    }
}

struct DeadlineStream {
    stream: UnixStream,
    deadline: Instant,
}
impl Read for DeadlineStream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let left = self
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "CI deadline elapsed")
            })?;
        self.stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        self.stream.read(bytes)
    }
}

pub fn now() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|t| t.as_secs())
        .map_err(|e| e.to_string())
}

pub fn run(config: &Config, id: &str, credentials: &Path, runtime: &Path) -> Result<(), String> {
    if !reference(id) || config.target_key != config.start_pins.target {
        return Err("invalid installed CI identity".into());
    }
    let assignment: JobAssignment = adapter::read_json(&credentials.join("assignment"))?;
    if adapter::id(&assignment) != id {
        return Err("attempt service identity mismatch".into());
    }
    let stage: Stage = adapter::read_json(&credentials.join("stage"))?;
    let authorized =
        AuthorizedInput::verify(&stage.evidence, &assignment, &config.start_pins, now()?)?;
    let input = authorized.input();
    config.installed.image(input)?;
    let mut secrets = BTreeMap::new();
    for value in &stage.secrets {
        if !input.secrets.contains(&value.reference)
            || secrets
                .insert(value.name.clone(), value.value.clone())
                .is_some()
        {
            return Err("staged secret is absent from the signed input".into());
        }
    }
    if stage.secrets.len() != input.secrets.len() {
        return Err("protected material is incomplete".into());
    }
    let mut store = AttemptStore::open(&config.spool, &authorized)?;
    if store.journal().state != State::Prepared {
        return Ok(());
    }
    let cancelled = config.spool.join("desired").join(format!("{id}.cancelled"));
    if cancelled.exists() {
        store.cancel_prepared()?;
        return Ok(());
    }
    let source = config.spool.join("inputs").join(&input.source);
    let file = File::open(&source).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if stage.source_length == 0
        || stage.source_length > size
        || size - stage.source_length >= 512
        || guest::stream_hash(file.take(stage.source_length))? != input.source
    {
        return Err("staged encrypted source is missing or corrupt".into());
    }
    let remaining = input
        .requirements
        .scratch_bytes
        .checked_sub(size.checked_mul(2).ok_or("source size overflow")?)
        .and_then(|n| n.checked_sub(128 * 1024 * 1024))
        .ok_or("source exceeds admitted scratch capacity")?;
    let virtual_size = (remaining / 2) / (1024 * 1024) * (1024 * 1024);
    let output_capacity = remaining / 4;
    fs::create_dir_all(runtime).map_err(|e| e.to_string())?;
    let attempt_data = config.spool.join("disks").join(id);
    fs::create_dir_all(&attempt_data).map_err(|e| e.to_string())?;
    let disk = attempt_data.join("guest.qcow2");
    let source_disk = attempt_data.join("source.raw");
    let key = runtime.join("disk.key");
    let request_file = runtime.join("request.json");
    let socket = runtime.join("result.sock");
    let _cleanup = Ephemeral {
        paths: vec![
            key.clone(),
            request_file.clone(),
            socket.clone(),
            disk.clone(),
            source_disk.clone(),
        ],
    };
    let mut random = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(&mut *random).map_err(|e| e.to_string())?;
    let passphrase = Zeroizing::new(hex::encode(random.as_slice()));
    atomic_write(&key, passphrase.as_bytes())?;
    let request = guest::Request {
        signed_input: stage.evidence.input.clone(),
        assignment: assignment.clone(),
        input_digest: store.journal().input_digest.clone(),
        source_length: stage.source_length,
        source_key: stage.source_key,
        output_key: stage.output_key,
        secrets,
    };
    let bytes = Zeroizing::new(serde_json::to_vec(&request).map_err(|e| e.to_string())?);
    atomic_write(&request_file, &bytes)?;
    // Only ciphertext is copied to persistent scratch. Padding belongs to the
    // virtual block device; the authenticated blob reader uses its exact size.
    fs::copy(&source, &source_disk).map_err(|e| e.to_string())?;
    File::options()
        .write(true)
        .open(&source_disk)
        .and_then(|f| f.set_len(size.div_ceil(512) * 512))
        .map_err(|e| e.to_string())?;
    let status = config
        .installed
        .create_disk(input, &disk, &key, virtual_size)?
        .stdout(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("encrypted guest disk creation failed".into());
    }
    // Preparation may take longer than a grant's freshness window. Never turn
    // a once-valid staged grant into authority for a delayed first execution.
    let authorized =
        AuthorizedInput::verify(&stage.evidence, &assignment, &config.start_pins, now()?)?;
    if cancelled.exists() {
        store.cancel_prepared()?;
        return Ok(());
    }
    store.start(&authorized, now()?)?;
    let result = (|| {
        let mut machine = Machine(
            config
                .installed
                .launch(
                    authorized.input(),
                    &disk,
                    &key,
                    &request_file,
                    &source_disk,
                    &socket,
                )?
                .stdout(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?,
        );
        let deadline = Instant::now() + Duration::from_secs(authorized.input().timeout_seconds);
        let stream = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(_)
                    if Instant::now() < deadline
                        && machine.0.try_wait().map_err(|e| e.to_string())?.is_none() =>
                {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Err(_) => return Err("guest did not start its result channel".into()),
            }
        };
        let output = guest::receive(
            DeadlineStream { stream, deadline },
            &config.spool.join("outputs").join(id),
            output_capacity,
        )?;
        // Terminate the whole VM before releasing disk keys or reporting final
        // output. Guest background processes cannot outlive the attempt.
        drop(machine);
        store.candidate(output, &authorized)
    })();
    if result.is_err() {
        store.lost()?;
    }
    result
}

//! Linux installed execution host. Lifecycle is owned by the per-attempt unit,
//! independent of the controller connection or agent service's lifetime.
use crate::{
    adapter::{self, Config},
    atomic_write, guest, AttemptStore, AuthorizedInput, State,
};
use commonty_control_worker::protocol::{reference, JobAssignment};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

pub use commonty_ci_client::transport::{Material, Stage};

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
    stage.verify_manifest(&assignment)?;
    let authorized =
        AuthorizedInput::verify(&stage.evidence, &assignment, &config.start_pins, std::fs::read_to_string(credentials.join("owner")).ok().map(|k| k.trim().to_string()), now()?)?;
    let input = authorized.input();
    // a label's current image is chosen once, here, and named in the output
    let image = config.installed.image(input)?.0.clone();
    let mut secrets = BTreeMap::new();
    let mut references = std::collections::BTreeSet::new();
    for value in &stage.secrets {
        if !input.secrets.contains(&value.reference)
            || !references.insert(value.reference.clone())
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
    // a public job's source is the bundle the box made (the guest checks the
    // commit out by its hash); a private one's the sealed bytes delivered
    let git = input.git_source();
    let source = if git {
        crate::transport::bundle_path(config, id)
    } else {
        config.spool.join("inputs").join(&input.source)
    };
    let file = File::open(&source).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let source_length = if git { size } else { stage.source_length };
    if git {
        if size == 0 || size > input.requirements.scratch_bytes / 8 {
            return Err("the job's bundle is missing or too large".into());
        }
    } else if stage.source_length == 0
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
        source_length,
        source_key: stage.source_key,
        output_key: stage.output_key,
        secrets,
        image,
    };
    let bytes = Zeroizing::new(serde_json::to_vec(&request).map_err(|e| e.to_string())?);
    atomic_write(&request_file, &bytes)?;
    let windows = config.installed.chosen(input, &request.image)?.os == commonty_ci_client::Os::Windows;
    // Only ciphertext is copied to persistent scratch. Padding belongs to the
    // virtual block device; the authenticated blob reader uses its exact size.
    // A Windows guest finds its disks by a first sector naming each.
    if windows {
        let mut out = File::create(&source_disk).map_err(|e| e.to_string())?;
        out.write_all(&sector(crate::vm::WINDOWS_SOURCE, source_length)).map_err(|e| e.to_string())?;
        std::io::copy(&mut File::open(&source).map_err(|e| e.to_string())?, &mut out).map_err(|e| e.to_string())?;
        out.set_len(whole_mib(crate::vm::SECTOR + size)).map_err(|e| e.to_string())?;
    } else {
        fs::copy(&source, &source_disk).map_err(|e| e.to_string())?;
        File::options()
            .write(true)
            .open(&source_disk)
            .and_then(|f| f.set_len(size.div_ceil(512) * 512))
            .map_err(|e| e.to_string())?;
    }
    let status = config
        .installed
        .create_disk(input, &request.image, &disk, &key, virtual_size)?
        .stdout(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("encrypted guest disk creation failed".into());
    }
    // Preparation may take longer than a grant's freshness window. Never turn
    // a once-valid staged grant into authority for a delayed first execution.
    let authorized =
        AuthorizedInput::verify(&stage.evidence, &assignment, &config.start_pins, std::fs::read_to_string(credentials.join("owner")).ok().map(|k| k.trim().to_string()), now()?)?;
    if cancelled.exists() {
        store.cancel_prepared()?;
        return Ok(());
    }
    store.start(&authorized, &request.image, now()?)?;
    if windows {
        let result = run_windows(
            config,
            &authorized,
            &request.image,
            &bytes,
            &disk,
            &key,
            &source_disk,
            runtime,
            &attempt_data,
            id,
            output_capacity,
        )
        .and_then(|output| store.candidate(output, &authorized));
        if result.is_err() {
            store.lost()?;
        }
        return result;
    }
    let result = (|| {
        let mut machine = Machine(
            config
                .installed
                .launch(
                    authorized.input(),
                    &request.image,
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

/// A Windows guest's disks are whole MiB: QEMU's IDE disk crashed on an odd
/// number of sectors, and Windows lists no disk of a few sectors
fn whole_mib(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 20).max(1) << 20
}

/// The first sector of a disk given to a Windows guest: what it is, and the
/// length of what follows
fn sector(kind: &[u8; 8], length: u64) -> [u8; 512] {
    let mut head = [0u8; 512];
    head[..8].copy_from_slice(kind);
    head[8..16].copy_from_slice(&length.to_le_bytes());
    head
}

/// A Windows job: the request on a disk in the runtime directory (memory,
/// like the fw_cfg file of a Linux guest), the TPM's state there too, a copy
/// of the firmware's variables, and the result read from the output disk
/// once the guest has powered off
#[allow(clippy::too_many_arguments)]
fn run_windows(
    config: &Config,
    authorized: &AuthorizedInput,
    image: &str,
    request: &[u8],
    disk: &Path,
    key: &Path,
    source_disk: &Path,
    runtime: &Path,
    attempt_data: &Path,
    id: &str,
    output_capacity: u64,
) -> Result<commonty_ci_client::Output, String> {
    let firmware = config.installed.windows.as_ref().ok_or("this box runs no Windows guests")?;
    let request_disk = runtime.join("request.disk");
    let vars = runtime.join("vars.fd");
    let tpm_dir = runtime.join("tpm");
    let tpm = runtime.join("tpm.sock");
    let output_disk = attempt_data.join("output.raw");
    struct Cleanup(Vec<PathBuf>, PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for path in &self.0 {
                let _ = fs::remove_file(path);
            }
            let _ = fs::remove_dir_all(&self.1);
        }
    }
    let _cleanup = Cleanup(vec![request_disk.clone(), vars.clone(), tpm.clone(), output_disk.clone()], tpm_dir.clone());
    let mut padded = Zeroizing::new(sector(crate::vm::WINDOWS_REQUEST, request.len() as u64).to_vec());
    padded.extend_from_slice(request);
    let whole = whole_mib(padded.len() as u64) as usize;
    padded.resize(whole, 0);
    atomic_write(&request_disk, &padded)?;
    // the store's copy is read-only; the firmware writes its variables
    fs::write(&vars, fs::read(&firmware.vars).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::create_dir_all(&tpm_dir).map_err(|e| e.to_string())?;
    let mut output = File::create(&output_disk).map_err(|e| e.to_string())?;
    output.write_all(&sector(crate::vm::WINDOWS_OUTPUT, output_capacity)).map_err(|e| e.to_string())?;
    output.set_len(whole_mib(crate::vm::SECTOR + output_capacity)).map_err(|e| e.to_string())?;
    drop(output);
    // a TPM for this job only, gone with it
    let _tpm = Machine(
        std::process::Command::new(&firmware.swtpm)
            .env_clear()
            .args(["socket", "--tpm2", "--tpmstate"])
            .arg(format!("dir={}", tpm_dir.display()))
            .arg("--ctrl")
            .arg(format!("type=unixio,path={}", tpm.display()))
            .args(["--flags", "startup-clear"])
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?,
    );
    let deadline = Instant::now() + Duration::from_secs(authorized.input().timeout_seconds);
    while !tpm.exists() {
        if Instant::now() > deadline {
            return Err("the job's TPM did not start".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut machine = Machine(
        config
            .installed
            .launch_windows(authorized.input(), image, disk, key, &request_disk, source_disk, &output_disk, &vars, &tpm)?
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?,
    );
    // the guest powers off when its output is written
    loop {
        if machine.0.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if Instant::now() > deadline {
            return Err("the Windows job ran out of time".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    drop(machine);
    let mut file = File::open(&output_disk).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(crate::vm::SECTOR)).map_err(|e| e.to_string())?;
    // a guest that failed says why (the executor's own message, bounded)
    let mut head = [0u8; 12];
    file.read_exact(&mut head).map_err(|e| e.to_string())?;
    if &head[..8] == b"CMTCIERR" {
        let length = (u32::from_le_bytes(head[8..].try_into().unwrap()) as usize).min(512);
        let mut message = vec![0u8; length];
        file.read_exact(&mut message).map_err(|e| e.to_string())?;
        let text: String = String::from_utf8_lossy(&message).chars().filter(|c| !c.is_control()).collect();
        return Err(format!("the Windows guest failed: {text}"));
    }
    file.seek(SeekFrom::Start(crate::vm::SECTOR)).map_err(|e| e.to_string())?;
    guest::receive(file.take(output_capacity), &config.spool.join("outputs").join(id), output_capacity)
}

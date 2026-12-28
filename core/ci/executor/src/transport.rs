//! Fixed box-side data plane. Authenticated chunk requests can only address an
//! admitted attempt and its immutable ciphertext; no caller supplies host paths.
use crate::{
    adapter::{self, Config},
    atomic_write, Journal,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use commonty_ci_client::{
    digest,
    transport::{self, Chunk, Read, CHUNK},
};
use commonty_control_worker::protocol::{reference, JobAssignment};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read as _, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    assignment: JobAssignment,
    input_digest: String,
    source: String,
    length: u64,
    upload_until: u64,
    /// the owner key a private job's permit was checked against at staging
    /// (run as root, which alone reads the owner record); the attempt unit,
    /// which runs as the CI user, checks the permit against this
    #[serde(default)]
    owner_key: Option<String>,
    /// an attempt of a run this box holds the pack of (stage_run)
    #[serde(default)]
    run: bool,
}
#[derive(Serialize)]
pub struct Info {
    pub encryption_key: String,
    pub protocol: u32,
}
fn keys(config: &Config) -> PathBuf {
    config.private_dir.join("transport.key")
}
fn key(config: &Config) -> Result<crypto_box::SecretKey, String> {
    let bytes = Zeroizing::new(fs::read(keys(config)).map_err(|e| e.to_string())?);
    let secret: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| "invalid CI transport key")?;
    Ok(crypto_box::SecretKey::from_bytes(secret))
}
pub fn initialize(config: &Config) -> Result<(), String> {
    fs::create_dir_all(&config.private_dir).map_err(|e| e.to_string())?;
    let _lock = lock(&config.private_dir.join("key.lock"))?;
    if keys(config).exists() {
        key(config)?;
        return Ok(());
    }
    let mut secret = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(secret.as_mut()).map_err(|e| e.to_string())?;
    atomic_write(&keys(config), secret.as_ref())
}
pub fn info(config: &Config) -> Result<Info, String> {
    Ok(Info {
        encryption_key: hex::encode(key(config)?.public_key().as_bytes()),
        protocol: 1,
    })
}
fn lock(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    Ok(file)
}
fn paths(config: &Config, id: &str) -> Result<(PathBuf, PathBuf), String> {
    if !reference(id) {
        return Err("invalid CI transfer attempt".into());
    }
    Ok((
        config
            .private_dir
            .join("transfers")
            .join(format!("{id}.json")),
        config.spool.join("desired").join(format!("{id}.lock")),
    ))
}
fn active(config: &Config, id: &str) -> Result<(), String> {
    if config
        .spool
        .join("desired")
        .join(format!("{id}.cancelled"))
        .exists()
    {
        return Err("CI attempt is cancelled".into());
    }
    Ok(())
}
#[derive(Serialize)]
pub struct Staged {
    pub id: String,
    pub job: String,
    pub source: String,
    /// a public job's own words, from its signed input: the box's check of
    /// the run must name these (docs/design/ci.md, Carrying a public job)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public: Option<PublicJob>,
}
#[derive(Serialize)]
pub struct PublicJob {
    pub revision: String,
    pub workflow: String,
    pub job_name: String,
    /// the matrix leg's name, when not the job's id
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub event: String,
    /// `owner/name`, from the signed context
    pub repository: Option<String>,
}
pub fn stage(config: &Config, ciphertext: &[u8], now: u64) -> Result<Staged, String> {
    let delivery = transport::open(ciphertext, &key(config)?)?;
    let a = &delivery.assignment;
    delivery.stage.verify_manifest(a)?;
    let authorized = commonty_ci_client::start::verify_preparation(
        &delivery.stage.evidence,
        a,
        &config.start_pins,
        adapter::owner_key(config).as_deref(),
        now,
    )?;
    if let Some(sequence) = authorized.owner_sequence() {
        adapter::take_owner_sequence(config, delivery.assignment.box_epoch, sequence, &adapter::id(&delivery.assignment))?;
    }
    config.installed.image(authorized.input())?;
    let input = authorized.input();
    let id = adapter::id(a);
    let (record_path, lock_path) = paths(config, &id)?;
    let _lock = lock(&lock_path)?;
    active(config, &id)?;
    let desired: JobAssignment =
        adapter::read_json(&config.spool.join("desired").join(format!("{id}.json")))?;
    // a public job's source is its commit, bundled by the box (local_bundle):
    // nothing sealed is delivered for it
    let sized = if input.git_source() {
        delivery.stage.source_length == 0
    } else {
        delivery.stage.source_length != 0 && delivery.stage.source_length <= a.requirements.scratch_bytes / 8
    };
    if desired != *a || !sized {
        return Err("CI delivery lacks current placement or admitted input space".into());
    }
    let journal_path = config
        .spool
        .join(&a.job)
        .join(format!(
            "{}-{}-{}-{}",
            a.box_epoch, a.id, a.attempt, a.generation
        ))
        .join("journal.json");
    if journal_path.exists() {
        let journal: Journal = adapter::read_json(&journal_path)?;
        if journal.assignment != *a || journal.state != crate::State::Prepared {
            return Err("CI material delivery is only valid before execution".into());
        }
    }
    let record = Record {
        assignment: a.clone(),
        input_digest: digest(
            &serde_json::to_vec(&delivery.stage.evidence.input).map_err(|e| e.to_string())?,
        ),
        source: input.source.clone(),
        length: delivery.stage.source_length,
        upload_until: now.saturating_add(24 * 3600),
        owner_key: authorized.owner_sequence().and(adapter::owner_key(config)),
        run: false,
    };
    let mut record = record;
    if record_path.exists() {
        let old: Record = adapter::read_json(&record_path)?;
        // the bundle the box made stays with the attempt
        if input.git_source() {
            record.length = old.length;
        }
        if old.assignment != record.assignment
            || old.source != record.source
            || old.length != record.length
            || old.input_digest != record.input_digest
            || old.run
        {
            return Err("CI refresh changed immutable transfer".into());
        }
    }
    fs::create_dir_all(record_path.parent().unwrap()).map_err(|e| e.to_string())?;
    atomic_write(
        &record_path,
        &serde_json::to_vec(&record).map_err(|e| e.to_string())?,
    )?;
    fs::create_dir_all(config.runtime.join("inbox")).map_err(|e| e.to_string())?;
    let bytes = Zeroizing::new(serde_json::to_vec(&delivery.stage).map_err(|e| e.to_string())?);
    atomic_write(
        &config.runtime.join("inbox").join(format!("{id}.json")),
        &bytes,
    )?;
    // what the box's check must name, of a private job too
    let public = Some(PublicJob {
        revision: input.revision.clone(),
        workflow: input.workflow.clone(),
        job_name: input.job_name.clone(),
        name: input.resolved.as_ref().map(|r| r.name.clone()).filter(|n| !n.is_empty()),
        event: input.event.clone(),
        repository: input.context.as_ref().and_then(|c| c.github["repository"].as_str().map(str::to_string)),
    });
    Ok(Staged {
        id,
        job: a.job.clone(),
        source: record.source,
        public,
    })
}
/// An attempt of a run this box holds the pack of (machines.rs), which
/// `Runner` has just let start: staged as a delivery is, without one. `own`:
/// the run is the box owner's, and the attempt starts only while they are.
pub fn stage_run(config: &Config, a: &JobAssignment, stage: &transport::Stage, own: bool, now: u64) -> Result<(), String> {
    stage.verify_manifest(a)?;
    let authorized = crate::AuthorizedInput::verify_run(&stage.evidence, a, &config.start_pins, own, now)?;
    config.installed.image(authorized.input())?;
    let owner_key = match own {
        true => Some(adapter::owner_key(config).ok_or("this box has no owner now")?),
        false => None,
    };
    let id = adapter::id(a);
    let (record_path, lock_path) = paths(config, &id)?;
    let _lock = lock(&lock_path)?;
    active(config, &id)?;
    let record = Record {
        assignment: a.clone(),
        input_digest: authorized.input_digest.clone(),
        source: authorized.input().source.clone(),
        length: stage.source_length,
        upload_until: now.saturating_add(3600),
        owner_key,
        run: true,
    };
    if record_path.exists() {
        let old: Record = adapter::read_json(&record_path)?;
        if !old.run || old.assignment != record.assignment || old.input_digest != record.input_digest || old.source != record.source {
            return Err("CI refresh changed immutable transfer".into());
        }
    }
    fs::create_dir_all(record_path.parent().ok_or("no transfer folder")?).map_err(|e| e.to_string())?;
    atomic_write(&record_path, &serde_json::to_vec(&record).map_err(|e| e.to_string())?)?;
    fs::create_dir_all(config.runtime.join("inbox")).map_err(|e| e.to_string())?;
    let bytes = Zeroizing::new(serde_json::to_vec(stage).map_err(|e| e.to_string())?);
    atomic_write(&config.runtime.join("inbox").join(format!("{id}.json")), &bytes)
}
/// Whether the attempt was staged by `stage_run`
pub fn staged_run(config: &Config, id: &str) -> bool {
    paths(config, id).ok().and_then(|(record, _)| adapter::read_json::<Record>(&record).ok()).is_some_and(|r| r.run)
}
#[derive(Serialize)]
pub struct Stored {
    pub offset: u64,
    pub complete: bool,
}
pub fn store(config: &Config, request: &Chunk, now: u64) -> Result<Stored, String> {
    store_checked(config, request, now, true)
}
/// The box's own agent, which read the sealed source from the owner's space
/// in its store (docs/design/ci.md, Carrying a private job): the same store,
/// without the submitter's signature on each chunk. The whole is still
/// checked against the source digest the signed input names, and only root
/// runs this executable.
pub fn store_local(config: &Config, request: &Chunk, now: u64) -> Result<Stored, String> {
    store_checked(config, request, now, false)
}
fn store_checked(config: &Config, request: &Chunk, now: u64, signed: bool) -> Result<Stored, String> {
    if request.bytes.len() > CHUNK.div_ceil(3) * 4 {
        return Err("oversized CI chunk".into());
    }
    let (path, lock_path) = paths(config, &request.attempt)?;
    let _lock = lock(&lock_path)?;
    let record: Record = adapter::read_json(&path)?;
    if signed {
        request.verify(&record.assignment.subject, now)?;
    }
    active(config, &request.attempt)?;
    if !reference(&record.source) {
        return Err("this attempt's source is not sealed bytes".into());
    }
    if record.upload_until <= now {
        return Err("CI upload reservation expired".into());
    }
    let bytes = STANDARD.decode(&request.bytes).map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() > CHUNK {
        return Err("invalid CI chunk size".into());
    }
    let end = request
        .offset
        .checked_add(bytes.len() as u64)
        .ok_or("CI chunk offset overflow")?;
    if end > record.length {
        return Err("CI input exceeds admitted size".into());
    }
    let directory = config.spool.join("inputs");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let final_path = directory.join(&record.source);
    let partial = directory.join(format!("{}.partial", request.attempt));
    let finished = final_path.exists();
    let mut file = OpenOptions::new()
        .read(true)
        .write(!finished)
        .create(!finished)
        .truncate(false)
        .open(if finished { &final_path } else { &partial })
        .map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if request.offset > size || (request.offset < size && end > size) {
        return Err("CI chunks must be sequential or an exact retransmission".into());
    }
    file.seek(SeekFrom::Start(request.offset))
        .map_err(|e| e.to_string())?;
    if request.offset < size || finished {
        let mut old = vec![0; bytes.len()];
        file.read_exact(&mut old).map_err(|e| e.to_string())?;
        if old != bytes {
            return Err("CI chunk retransmission differs".into());
        }
    } else {
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    let offset = size.max(end);
    if offset == record.length && !finished {
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        if crate::guest::stream_hash(&mut file)? != record.source {
            return Err("CI source digest mismatch".into());
        }
        // Only ciphertext becomes readable by the isolated CI service user.
        // The inputs directory remains mode0700; transport keys/records do not.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&partial, fs::Permissions::from_mode(0o644))
                .map_err(|e| e.to_string())?;
        }
        fs::rename(&partial, &final_path).map_err(|e| e.to_string())?;
        File::open(&directory)
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())?;
    }
    Ok(Stored {
        offset,
        complete: offset == record.length,
    })
}
/// A public job's source (docs/design/ci.md, Carrying a public job): the
/// bundle the box's own agent (root) made from the public repository at the
/// commit, for an attempt staged with a `git:` source of that commit. The
/// guest checks the commit out by its hash, which is the source's integrity.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub attempt: String,
    pub commit: String,
    pub path: PathBuf,
}
pub fn bundle_path(config: &Config, attempt: &str) -> PathBuf {
    config.spool.join("inputs").join(format!("{attempt}.bundle"))
}
pub fn local_bundle(config: &Config, request: &Bundle, now: u64) -> Result<Stored, String> {
    let (path, lock_path) = paths(config, &request.attempt)?;
    let _lock = lock(&lock_path)?;
    let mut record: Record = adapter::read_json(&path)?;
    active(config, &request.attempt)?;
    if record.source.strip_prefix("git:") != Some(request.commit.as_str()) || record.upload_until <= now {
        return Err("this attempt takes no bundle of that commit".into());
    }
    let a = &record.assignment;
    let journal = config
        .spool
        .join(&a.job)
        .join(format!("{}-{}-{}-{}", a.box_epoch, a.id, a.attempt, a.generation))
        .join("journal.json");
    if journal.exists() && adapter::read_json::<Journal>(&journal)?.state != crate::State::Prepared {
        return Err("CI material delivery is only valid before execution".into());
    }
    let size = fs::metadata(&request.path).map_err(|e| e.to_string())?.len();
    if size == 0 || size > a.requirements.scratch_bytes / 8 {
        return Err("the bundle exceeds the admitted input space".into());
    }
    let directory = config.spool.join("inputs");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let partial = directory.join(format!("{}.bundle.partial", request.attempt));
    let copied = fs::copy(&request.path, &partial).map_err(|e| e.to_string())?;
    if copied != size {
        return Err("the bundle changed while it was taken".into());
    }
    File::open(&partial).and_then(|f| f.sync_all()).map_err(|e| e.to_string())?;
    // read by the CI user's attempt unit, as a private job's ciphertext is
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    }
    fs::rename(&partial, bundle_path(config, &request.attempt)).map_err(|e| e.to_string())?;
    File::open(&directory).and_then(|f| f.sync_all()).map_err(|e| e.to_string())?;
    record.length = size;
    atomic_write(&path, &serde_json::to_vec(&record).map_err(|e| e.to_string())?)?;
    Ok(Stored { offset: size, complete: true })
}
#[derive(Serialize)]
pub struct Part {
    pub bytes: String,
    pub eof: bool,
}
pub fn read(config: &Config, request: &Read, now: u64) -> Result<Part, String> {
    read_checked(config, request, now, true)
}
/// The box's own agent reading an attempt's results to put them in the
/// owner's space: they are sealed with the owner's output key, so the box
/// handles ciphertext only
pub fn read_local(config: &Config, request: &Read, now: u64) -> Result<Part, String> {
    read_checked(config, request, now, false)
}
fn read_checked(config: &Config, request: &Read, now: u64, signed: bool) -> Result<Part, String> {
    if !reference(&request.digest) || request.limit == 0 || request.limit as usize > CHUNK {
        return Err("invalid CI read range".into());
    }
    let (path, _) = paths(config, &request.attempt)?;
    let record: Record = adapter::read_json(&path)?;
    if signed {
        request.verify(&record.assignment.subject, now)?;
    }
    let a = &record.assignment;
    let journal: Journal = adapter::read_json(
        &config
            .spool
            .join(&a.job)
            .join(format!(
                "{}-{}-{}-{}",
                a.box_epoch, a.id, a.attempt, a.generation
            ))
            .join("journal.json"),
    )?;
    if journal.assignment != *a {
        return Err("CI output assignment mismatch".into());
    }
    let output = journal.output.ok_or("CI attempt has no candidate")?;
    let report = serde_json::to_vec(&output).map_err(|e| e.to_string())?;
    if digest(&report) == request.digest {
        let offset = usize::try_from(request.offset).map_err(|_| "CI read offset")?;
        if offset > report.len() {
            return Err("CI read outside report".into());
        }
        let end = report.len().min(offset + request.limit as usize);
        return Ok(Part {
            bytes: STANDARD.encode(&report[offset..end]),
            eof: end == report.len(),
        });
    }
    if request.digest != output.artifacts && request.digest != output.log {
        return Err("CI read is not a result of this attempt".into());
    }
    let mut file = File::open(
        config
            .spool
            .join("outputs")
            .join(&request.attempt)
            .join(&request.digest),
    )
    .map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if request.offset > size {
        return Err("CI read outside blob".into());
    }
    file.seek(SeekFrom::Start(request.offset))
        .map_err(|e| e.to_string())?;
    let mut bytes = vec![0; (size - request.offset).min(request.limit as u64) as usize];
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    Ok(Part {
        eof: request.offset + bytes.len() as u64 == size,
        bytes: STANDARD.encode(bytes),
    })
}

/// The owner key a private job was staged under (None for public jobs).
pub fn staged_owner(config: &Config, id: &str) -> Option<String> {
    let (record, _) = paths(config, id).ok()?;
    adapter::read_json::<Record>(&record).ok()?.owner_key
}
/// Kept back for the host's own services and caches
const HOST_MEMORY: u64 = 4 << 30;
const JOBS_AT_ONCE: u32 = 4;

/// `capacity` of this machine
pub fn capacity_here(config: &Config) -> commonty_ci_workflow::images::Capacity {
    capacity(
        std::thread::available_parallelism().map_or(1, |n| n.get() as u64),
        &fs::read_to_string("/proc/meminfo").unwrap_or_default(),
        config.jobs_at_once,
    )
}

/// What the box gives all its jobs together: its cores, and its memory
/// (`MemTotal` of `meminfo`) less the host's part; one job when unknown
pub fn capacity(cores: u64, meminfo: &str, jobs: Option<u32>) -> commonty_ci_workflow::images::Capacity {
    let total = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok())
        .map_or(0, |k| k.saturating_mul(1024));
    commonty_ci_workflow::images::Capacity {
        cpu_millis: cores.saturating_mul(1000),
        memory_bytes: total.saturating_sub(HOST_MEMORY),
        jobs: jobs.unwrap_or(JOBS_AT_ONCE).max(1),
    }
}


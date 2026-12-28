//! Local control-agent protocol. This executable is installed by a signed OS
//! release and invoked by the privileged agent, never exposed as an HTTP API.
use crate::{atomic_write, Journal, State};
use commonty_ci_client::{digest, Output};
use commonty_control_worker::protocol::{
    reference, AttemptResult, EffectClass, EffectOutcome, JobAssignment,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub assignment: JobAssignment,
    pub subject: String,
    pub action: Action,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Ensure,
    Cancel,
    Status,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub job: String,
    pub assignment: u64,
    pub attempt: u64,
    pub generation: u64,
    pub state: String,
    pub candidate: Option<AttemptResult>,
    /// still running, and a step of it has already failed
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failing: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub spool: PathBuf,
    pub private_dir: PathBuf,
    pub runtime: PathBuf,
    pub target_key: String,
    pub start_pins: commonty_ci_client::start::Pins,
    pub installed: crate::vm::Installed,
    pub systemd_run: PathBuf,
    pub systemctl: PathBuf,
    pub executable: PathBuf,
    /// Service account subject to the installed egress firewall.
    pub user: String,
    /// What the box adds at run time, readable by the CI user: its own key
    /// (`target-key`, written by the control agent) and the images it has
    /// made ready (`images.json`, see `Catalog`)
    #[serde(default)]
    pub installed_dir: Option<PathBuf>,
    /// ZFS, for each attempt's dataset (disks.rs); none: no job runs
    #[serde(default)]
    pub zfs: Option<PathBuf>,
    /// where the attempts' datasets are mounted: root's alone, beside the
    /// spool (disks.rs); none: no job runs
    #[serde(default)]
    pub disks: Option<PathBuf>,
    /// the owner's caches (cache.rs); none: jobs have none
    #[serde(default)]
    pub caches: Option<Caches>,
    /// the most jobs of its owner the box runs at once
    #[serde(default)]
    pub jobs_at_once: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Caches {
    /// writable by the CI user alone
    pub dir: PathBuf,
    /// the most all of them take on disk
    pub gib: u64,
}

/// Where a ready image came from: built on this box from the release's
/// signed revision, or (once the OS release is on Commonty) fetched from a
/// release, pinned by its hash. Either way the image is named by its SHA-256
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "lowercase")]
pub enum Source {
    Built { revision: String, attribute: String },
    Release { tag: String, file: String },
}

/// One ready image in `images.json`, by the SHA-256 of its file
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    pub name: String,
    pub path: PathBuf,
    pub os: commonty_ci_client::Os,
    pub architecture: commonty_ci_client::Architecture,
    pub virtual_size: u64,
    pub source: Source,
    /// the guest protocol the image's guest speaks (`crate::GUEST_PROTOCOL`)
    #[serde(default)]
    pub guest_protocol: u32,
    /// the version before the one that answers for its name now, kept until
    /// the next is ready so that jobs which took it still find it
    #[serde(default)]
    pub previous: bool,
    /// the engines it boots on (`crate::vm::Image::engines`), as its build
    /// says: an image built before Cloud Hypervisor names none, so QEMU
    #[serde(default = "commonty_vmm::qemu_only")]
    pub engines: Vec<commonty_vmm::Engine>,
}

pub type Catalog = std::collections::BTreeMap<String, Ready>;

/// The images a box has made ready, as the agent and executor read them;
/// an entry whose name is not a SHA-256 is never taken
pub fn ready_images(dir: &Path) -> Catalog {
    std::fs::read(dir.join("images.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Catalog>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|(hash, r)| reference(hash) && r.path.is_absolute() && r.guest_protocol == crate::GUEST_PROTOCOL)
        .collect()
}

/// The installed settings, with what the box added at run time: the images
/// it has made ready, and its own key as the target once the control agent
/// wrote it (the key is made on the box at its first start, so no release
/// can carry it)
pub fn load_config(path: &Path) -> Result<Config, String> {
    let mut config: Config = read_json(path)?;
    let Some(dir) = config.installed_dir.clone() else { return Ok(config) };
    for (hash, r) in ready_images(&dir) {
        config.installed.images.entry(hash).or_insert(crate::vm::Image {
            path: r.path,
            os: r.os,
            architecture: r.architecture,
            firmware: None,
            virtual_size: r.virtual_size,
            name: Some(r.name),
            previous: r.previous,
            engines: r.engines,
        });
    }
    if let Ok(text) = std::fs::read_to_string(dir.join("target-key")) {
        let key = text.trim();
        if !reference(key) {
            return Err("the box's target key does not read".into());
        }
        config.target_key = key.into();
        config.start_pins.target = key.into();
    }
    Ok(config)
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take((commonty_ci_client::MAX_MANIFEST * 4 + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > commonty_ci_client::MAX_MANIFEST * 4 {
        return Err("oversized local CI message".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// Stable per-attempt unit identity: input grant refreshes do not launch another
/// unit. The full assignment remains checked in the immutable desired record.
pub fn id(a: &JobAssignment) -> String {
    commonty_ci_client::attempt_id(a)
}

pub(crate) fn journal_path(config: &Config, a: &JobAssignment) -> PathBuf {
    config
        .spool
        .join(&a.job)
        .join(format!(
            "{}-{}-{}-{}",
            a.box_epoch, a.id, a.attempt, a.generation
        ))
        .join("journal.json")
}

fn candidate(output: &Output, effect: EffectClass) -> Result<AttemptResult, String> {
    Ok(AttemptResult {
        job: output.job.clone(),
        assignment: output.assignment,
        attempt: output.attempt,
        generation: output.generation,
        result: digest(&serde_json::to_vec(output).map_err(|e| e.to_string())?),
        artifacts: output.artifacts.clone(),
        verification: vec![],
        effect_outcome: if effect == EffectClass::Pure {
            EffectOutcome::KnownSucceeded
        } else {
            EffectOutcome::Unknown
        },
    })
}

fn remove_staged(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// A failed D-Bus query is not evidence that a VM stopped. Unknown unit names
/// have ActiveState=inactive; activating/deactivating units still own resources.
fn unit_inactive(config: &Config, unit: &str) -> Result<bool, String> {
    let output = Command::new(&config.systemctl)
        .args(["show", "--property=ActiveState", "--value", unit])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("cannot inspect CI unit state".into());
    }
    Ok(matches!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "inactive" | "failed"
    ))
}

#[derive(Debug, Serialize)]
pub struct Busy {
    pub busy: bool,
    pub draining: bool,
}
fn activation_lock(config: &Config) -> Result<File, String> {
    fs::create_dir_all(&config.private_dir).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(config.private_dir.join("activation.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok(lock)
}
/// The attempts whose units run now, each with what it was given
pub fn load(config: &Config) -> Result<commonty_ci_workflow::images::Load, String> {
    let mut load = commonty_ci_workflow::images::Load::default();
    let slot = commonty_control_worker::protocol::windows_slot(&config.target_key);
    for id in running(config)? {
        let a: JobAssignment = read_json(&config.spool.join("desired").join(format!("{id}.json")))?;
        let size = commonty_ci_workflow::images::Size {
            cpu_millis: a.requirements.cpu_millis,
            memory_bytes: a.requirements.memory_bytes,
            scratch_bytes: a.requirements.scratch_bytes,
        };
        load.add(size, a.requirements.named.iter().any(|n| n.id == slot));
    }
    Ok(load)
}
fn running(config: &Config) -> Result<Vec<String>, String> {
    let output = Command::new(&config.systemctl)
        .args([
            "list-units",
            "--all",
            "--no-legend",
            "--plain",
            "--no-pager",
            "--state=activating,active,reloading,deactivating",
            "commonty-ci-*.service",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("cannot inspect running CI services".into());
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(|_| "invalid CI unit listing")?
        .lines()
        .filter_map(|line| line.split_whitespace().next()?.strip_prefix("commonty-ci-")?.strip_suffix(".service"))
        .filter(|id| reference(id))
        .map(str::to_string)
        .collect())
}
/// Persist drain before observing services. The same lock encloses every start,
/// so an updater can wait without a new assignment racing its final busy check.
/// Query errors fail closed; only an explicit resume removes a persisted drain.
pub fn busy(config: &Config, drain: Option<bool>) -> Result<Busy, String> {
    let _lock = activation_lock(config)?;
    let marker = config.private_dir.join("draining");
    match drain {
        Some(true) => atomic_write(&marker, b"draining\n")?,
        Some(false) => {
            remove_staged(&marker)?;
            File::open(&config.private_dir)
                .and_then(|f| f.sync_all())
                .map_err(|e| e.to_string())?;
        }
        None => {}
    }
    Ok(Busy {
        busy: !running(config)?.is_empty(),
        draining: marker.exists(),
    })
}

pub fn reconcile(config: &Config, request: &Request) -> Result<Reply, String> {
    let _activation = activation_lock(config)?;
    let a = &request.assignment;
    a.requirements.validate()?;
    if !reference(&a.job)
        || !reference(&a.subject)
        || a.subject != request.subject
        || !reference(&a.manifest)
        || !reference(&a.contract)
        || !reference(&a.release)
        || a.id == 0
        || a.attempt == 0
        || a.generation == 0
        || a.box_epoch == 0
        || a.budget_minutes == 0
        || a.budget_minutes > 10080
        || a.grants.iter().any(|g| !reference(g))
    {
        return Err("invalid local CI assignment".into());
    }
    let id = id(a);
    let unit = format!("commonty-ci-{id}.service");
    let desired = config.spool.join("desired");
    fs::create_dir_all(&desired).map_err(|e| e.to_string())?;
    let path = desired.join(format!("{id}.json"));
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(desired.join(format!("{id}.lock")))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    match File::open(&path) {
        Ok(_) => {
            let previous: JobAssignment = read_json(&path)?;
            if previous != *a {
                return Err("attempt identity was already bound to another assignment".into());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if matches!(request.action, Action::Ensure) {
                atomic_write(&path, &serde_json::to_vec(a).map_err(|e| e.to_string())?)?;
            }
        }
        Err(e) => return Err(e.to_string()),
    }
    let cancellation = desired.join(format!("{id}.cancelled"));
    let staged = config.runtime.join("inbox").join(format!("{id}.json"));
    if matches!(request.action, Action::Cancel) {
        atomic_write(&cancellation, b"cancelled\n")?;
        remove_staged(&staged)?;
        let status = Command::new(&config.systemctl)
            .args(["stop", &unit])
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() && !unit_inactive(config, &unit)? {
            return Err("CI cancellation could not confirm VM termination".into());
        }
    }
    let mut journal = match File::open(journal_path(config, a)) {
        Ok(_) => Some(read_json::<Journal>(&journal_path(config, a))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    if let Some(j) = &journal {
        if j.assignment != *a {
            return Err("CI journal conflicts with desired assignment".into());
        }
    }
    if journal.as_ref().is_some_and(|j| j.state == State::Running) && unit_inactive(config, &unit)?
    {
        crate::AttemptStore::recover_inactive(&journal_path(config, a), a)?;
        journal = Some(read_json(&journal_path(config, a))?);
    }
    if matches!(request.action, Action::Ensure)
        && !config.private_dir.join("draining").exists()
        && !cancellation.exists()
        && staged.is_file()
        && journal.as_ref().is_none_or(|j| j.state == State::Prepared)
    {
        // A private job runs only while its box still has the owner it was
        // staged under: checked here, as root, against the fresh record.
        owner_still_current(config, &id, a.box_epoch)?;
        // Start at most one unit for this attempt. systemd rejects duplicate
        // live names, and the durable process lock/start gate remains decisive.
        if unit_inactive(config, &unit)? {
            let _ = Command::new(&config.systemctl)
                .args(["reset-failed", &unit])
                .status();
            // the owner key the job was staged under, handed to the unit (which
            // runs as the CI user and cannot read the owner record) as a credential
            let owner_file = config.runtime.join(format!("owner-{id}"));
            let owner = crate::transport::staged_owner(config, &id);
            if let Some(key) = &owner {
                crate::atomic_write(&owner_file, key.as_bytes())?;
            }
            let mut run = Command::new(&config.systemd_run);
            // an attempt of a run this box holds the pack of: said by root,
            // never by what was delivered
            if crate::transport::staged_run(config, &id) {
                let mark = config.runtime.join("run");
                crate::atomic_write(&mark, b"run")?;
                run.arg(format!("--property=LoadCredential=run:{}", mark.display()));
            }
            if owner.is_some() {
                run.arg(format!("--property=LoadCredential=owner:{}", owner_file.display()));
            }
            // the attempt's own dataset, its quota the job's scratch, made
            // before and destroyed after as root (disks.rs). Each in a unit
            // of its own: a mount made in this unit's mount namespace
            // (ProtectHome) would not be seen by its main process
            let helper = |what: String| {
                format!(
                    "+{} --wait --quiet --collect --property=Type=oneshot {} {what}",
                    config.systemd_run.display(),
                    config.executable.display()
                )
            };
            run.arg(format!(
                "--property=ExecStartPre={}",
                helper(format!("attempt-disk-create {id} {}", a.requirements.scratch_bytes))
            ))
            .arg(format!("--property=ExecStopPost={}", helper(format!("attempt-disk-destroy {id}"))));
            let status = run
                .args(["--quiet", "--collect", "--unit", &unit])
                .arg(format!("--property=User={}", config.user))
                .arg(format!("--property=RuntimeDirectory=commonty-ci-{id}"))
                .arg(format!(
                    "--property=LoadCredential=stage:{}",
                    staged.display()
                ))
                .arg(format!(
                    "--property=LoadCredential=assignment:{}",
                    path.display()
                ))
                .arg(format!(
                    "--property=MemoryMax={}",
                    a.requirements.memory_bytes
                ))
                .arg(format!(
                    "--property=CPUQuota={}%",
                    a.requirements.cpu_millis / 10
                ))
                .arg(format!(
                    "--property=RuntimeMaxSec={}",
                    a.budget_minutes * 60
                ))
                .args([
                    "--property=Type=exec",
                    "--property=MemorySwapMax=0",
                    // short of memory, a job (it runs again) goes before a
                    // member's computer (600, os/services/compute)
                    "--property=OOMScoreAdjust=800",
                    "--property=KillMode=control-group",
                    "--property=TimeoutStopSec=5",
                    "--property=UMask=0077",
                    "--property=NoNewPrivileges=yes",
                    "--property=ProtectHome=yes",
                ])
                .arg(&config.executable)
                .args(["run-attempt", &id])
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("failed to launch installed CI attempt service".into());
            }
            // Type=exec confirms systemd copied credentials before this returns.
            // Keep no second plaintext key copy in the RAM inbox.
            remove_staged(&staged)?;
        }
    }
    let state = match journal.as_ref().map(|j| j.state) {
        Some(State::Running) if cancellation.exists() => "unknown",
        Some(State::Prepared) | None if cancellation.exists() => "cancelled",
        Some(State::Prepared) => "prepared",
        Some(State::Running) => "running",
        Some(State::Candidate) => "candidate",
        Some(State::Unknown) => "unknown",
        Some(State::Accepted) => "accepted",
        Some(State::Cancelled) => "cancelled",
        None => "awaiting_input",
    };
    let output = journal
        .as_ref()
        .and_then(|j| j.output.as_ref())
        .map(|o| candidate(o, a.effect))
        .transpose()?;
    Ok(Reply {
        job: a.job.clone(),
        assignment: a.id,
        attempt: a.attempt,
        generation: a.generation,
        state: state.into(),
        candidate: output,
        failing: state == "running" && failing_mark(config, &id).exists(),
    })
}

/// Whether the attempt's unit is there, starting or stopping included
#[cfg(unix)]
pub(crate) fn unit_active(config: &Config, id: &str) -> Result<bool, String> {
    Ok(!unit_inactive(config, &format!("commonty-ci-{id}.service"))?)
}

/// Where the host says why an attempt it saw to its end has no result
pub fn ended_mark(config: &Config, id: &str) -> PathBuf {
    config.spool.join(format!("{id}.ended"))
}

/// Where the host marks an attempt whose job has a failed step
pub fn failing_mark(config: &Config, id: &str) -> PathBuf {
    config.spool.join(format!("{id}.failing"))
}

/// The key of this box's owner and its version (when the box joined), which
/// the control agent writes once the box has joined and clears when it
/// leaves: a private job's permit must be signed with it.
pub fn owner_key(config: &Config) -> Option<String> {
    owner_record(config).map(|(key, _)| key)
}

/// How long the control agent's word on the owner lasts: it writes it again
/// every few minutes from a fresh answer of the controller, and an older word
/// admits no private job.
pub const OWNER_FRESH: u64 = 30 * 60;

/// The owner's key and the record's version (when the box joined), if the
/// control agent wrote it recently.
pub fn owner_record(config: &Config) -> Option<(String, u64)> {
    #[derive(serde::Deserialize)]
    struct Owner {
        key: String,
        version: u64,
        at: u64,
    }
    let owner: Owner = serde_json::from_slice(&std::fs::read(config.private_dir.join("owner-key")).ok()?).ok()?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    if owner.at > now.saturating_add(60) || now.saturating_sub(owner.at) > OWNER_FRESH {
        return None;
    }
    commonty_control_worker::protocol::reference(&owner.key).then_some((owner.key, owner.version))
}

/// The box epoch the agent wrote beside the owner record (its current one).
pub fn owner_epoch(config: &Config) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(config.private_dir.join("owner-key")).ok()?).ok()?;
    v["box_epoch"].as_u64()
}

/// An owner permit's number is taken once: a higher one, or the same one again
/// for the same attempt (a retried delivery or the start after it). Numbers
/// count per owner key, owner record version and box epoch, and only for the
/// current ones the agent wrote; a mark of an earlier owner or epoch is dropped,
/// as no permit for it can be accepted again.
pub fn take_owner_sequence(config: &Config, box_epoch: u64, sequence: u64, attempt: &str) -> Result<(), String> {
    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    struct Mark {
        sequence: u64,
        attempt: String,
    }
    // the first format: one mark, for whatever owner was current then
    #[derive(serde::Deserialize)]
    struct Old {
        sequence: u64,
        attempt: String,
    }
    let (owner, version) = owner_record(config).ok_or("this box has no owner")?;
    if owner_epoch(config) != Some(box_epoch) {
        return Err("owner permit is for another epoch of this box".into());
    }
    let current = format!("{owner}/{version}/{box_epoch}");
    let path = config.private_dir.join("owner-sequence");
    let _lock = {
        let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path.with_extension("lock")).map_err(|e| e.to_string())?;
        f.lock().map_err(|e| e.to_string())?;
        f
    };
    let mut marks: std::collections::BTreeMap<String, Mark> = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(marks) => marks,
            Err(_) => {
                let old: Old = serde_json::from_slice(&bytes).map_err(|_| "owner permit marks are unreadable")?;
                [(current.clone(), Mark { sequence: old.sequence, attempt: old.attempt })].into()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(e) => return Err(e.to_string()),
    };
    // only the current owner, version and epoch are ever accepted: the
    // marks of earlier ones can go
    marks.retain(|k, _| *k == current);
    if let Some(seen) = marks.get(&current) {
        if sequence < seen.sequence || (sequence == seen.sequence && seen.attempt != attempt) {
            return Err("owner permit was already used".into());
        }
    }
    marks.insert(current, Mark { sequence, attempt: attempt.into() });
    if marks.len() > 64 {
        return Err("too many owner permit marks".into());
    }
    crate::atomic_write(&path, &serde_json::to_vec(&marks).map_err(|e| e.to_string())?)
}

/// A job staged under an owner's key may start only while the agent's fresh
/// owner record still names that key for this box epoch: an owner who left,
/// was banned or was replaced since staging runs nothing more here. A public
/// job (staged under no owner) needs no owner.
pub fn owner_still_current(config: &Config, id: &str, box_epoch: u64) -> Result<(), String> {
    let Some(staged) = crate::transport::staged_owner(config, id) else { return Ok(()) };
    if owner_key(config).as_deref() != Some(staged.as_str()) || owner_epoch(config) != Some(box_epoch) {
        return Err("the box's owner changed since this job was staged".into());
    }
    Ok(())
}

#[cfg(test)]
mod installed_tests {
    use super::*;

    #[test]
    fn ready_images_and_target_come_from_the_installed_dir() {
        let dir = std::env::temp_dir().join(format!("ci-installed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = "a".repeat(64);
        let catalog = serde_json::json!({
            good.clone(): {"name": "commonty", "path": "/nix/store/x/disk.qcow2", "os": "Linux",
                "architecture": "X86_64", "virtual_size": 12,
                "source": {"built": {"revision": "r", "attribute": "checks.x.ci-image-commonty"}}, "guest_protocol": crate::GUEST_PROTOCOL},
            "c".repeat(64): {"name": "older guest", "path": "/nix/store/y/disk.qcow2", "os": "Linux", "architecture": "X86_64",
                "virtual_size": 1, "source": {"release": {"tag": "v1", "file": "f"}}, "guest_protocol": 0},
            "not-a-hash": {"name": "bad", "path": "/x", "os": "Linux", "architecture": "X86_64",
                "virtual_size": 1, "source": {"release": {"tag": "v1", "file": "f"}}},
            "b".repeat(64): {"name": "relative", "path": "x.qcow2", "os": "Linux", "architecture": "X86_64",
                "virtual_size": 1, "source": {"release": {"tag": "v1", "file": "f"}}},
        });
        std::fs::write(dir.join("images.json"), catalog.to_string()).unwrap();
        let ready = ready_images(&dir);
        assert_eq!(ready.keys().collect::<Vec<_>>(), vec![&good]);
        assert_eq!(ready[&good].source, Source::Built { revision: "r".into(), attribute: "checks.x.ci-image-commonty".into() });
        // no catalog: nothing ready, never an error
        assert!(ready_images(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

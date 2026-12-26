//! Guest boot protocol and encrypted output stream. The host never mounts a
//! guest-written filesystem and never executes a file supplied by a workflow.
use crate::engine::{self, Tools};
use commonty_ci_client::{
    blob, digest, verify_input, Input, Output, Signed, ENGINE_REV, MAX_MANIFEST,
};
use commonty_control_worker::protocol::JobAssignment;
use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::Command,
};
use zeroize::Zeroize;

/// Only written to the host's private RAM-backed runtime directory and the
/// guest's per-job encrypted disk. No Debug implementation, no journal copy.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub signed_input: Signed,
    pub assignment: JobAssignment,
    pub input_digest: String,
    pub source_length: u64,
    pub source_key: [u8; 32],
    pub output_key: [u8; 32],
    pub secrets: BTreeMap<String, String>,
    /// the SHA-256 of the image the host booted for the job
    pub image: String,
}
impl Drop for Request {
    fn drop(&mut self) {
        self.source_key.zeroize();
        self.output_key.zeroize();
        for value in self.secrets.values_mut() {
            value.zeroize();
        }
    }
}

/// What a program needs from the guest's own environment once it is
/// cleared: nothing on Linux; on Windows the system's directories, without
/// which its programs do not start
pub fn system_env() -> Vec<(String, String)> {
    if cfg!(windows) {
        // and the machine's own names every Windows program and script may
        // read (GitHub's runners have them: `$env:OS` is how scripts tell)
        ["SystemRoot", "windir", "SystemDrive", "ComSpec", "PATHEXT", "TEMP", "TMP", "ProgramData",
         "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles", "CommonProgramFiles(x86)",
         "CommonProgramW6432", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "PROCESSOR_IDENTIFIER",
         "PROCESSOR_LEVEL", "PROCESSOR_REVISION", "OS", "COMPUTERNAME", "ALLUSERSPROFILE", "PUBLIC", "DriverData"]
            .iter()
            .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
            .collect()
    } else {
        Vec::new()
    }
}

/// The cache disk's mount (`core/ci/guest.nix`), when the job has one: a
/// filesystem of its own, which mkfs left its `lost+found` in
pub const CACHE: &str = "/var/cache/commonty";
pub fn cache_home() -> Option<std::path::PathBuf> {
    Path::new(CACHE).join("lost+found").is_dir().then(|| Path::new(CACHE).join("home"))
}

/// The image's script that keeps the cache within its disk and, on a run that
/// may write, adds what the job built in the Nix store (`core/ci/guest.nix`)
fn cache_script(what: &str) {
    let script = "/etc/commonty-ci/cache";
    if cache_home().is_some() && Path::new(script).exists() {
        // a cache that could not be tended leaves the next job colder
        let _ = Command::new(script).arg(what).status();
    }
}

/// Where a job's own homes are (Tools::homes): beside its workspace
pub fn homes(workspace: &Path) -> std::path::PathBuf {
    workspace.parent().unwrap_or(workspace).join("homes")
}

/// A job's home seeded from the image's (a toolchain manager's, which
/// updates in place): small files copied, the job's to rewrite; the rest
/// hard-linked, read-only to the job as the image's files are, so that
/// replacing one leaves the image's. Before any step runs; links in the
/// image's tree are refused.
pub fn seed_home(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        if kind.is_symlink() {
            return Err(format!("{}: a link in the image's home", entry.path().display()));
        } else if kind.is_dir() {
            seed_home(&entry.path(), &target)?;
        } else if entry.metadata().map_err(|e| e.to_string())?.len() < 1 << 20 {
            fs::copy(entry.path(), &target).map_err(|e| format!("{}: {e}", target.display()))?;
        } else {
            fs::hard_link(entry.path(), &target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(())
}

pub fn stream_hash(mut reader: impl Read) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}

pub fn blob_scope(job: &str, purpose: &str) -> [u8; 32] {
    Sha256::digest(format!("commonty-ci-output/v1\0{job}\0{purpose}").as_bytes()).into()
}

fn git(tools: &Tools, workspace: &Path, arguments: &[&str]) -> Result<(), String> {
    git_indexed(tools, workspace, &workspace.join(".git").join("index"), arguments)
}

fn git_indexed(tools: &Tools, workspace: &Path, index: &Path, arguments: &[&str]) -> Result<(), String> {
    let status = Command::new(&tools.git)
        .env_clear()
        .envs(system_env())
        .env("PATH", &tools.path)
        .env("HOME", workspace)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_INDEX_FILE", index)
        .current_dir(workspace)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.file.allow=always",
        ])
        // Windows: a repository's symlinks are checked out as plain files,
        // never links SYSTEM could later follow
        .args(if cfg!(windows) { &["-c", "core.symlinks=false"][..] } else { &[][..] })
        .args(arguments)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("guest Git checkout failed".into())
    }
}

/// Where the run's earlier artifacts are laid out for the job: the engine
/// uploads them again before its steps (engine::inherit_steps)
pub const INHERITED: &str = "commonty-inherited";

fn inherit_artifacts(tools: &Tools, workspace: &Path, bundle: &Path, commit: &str) -> Result<(), String> {
    if !(commit.len() == 40 || commit.len() == 64) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the run's artifacts are not named by a commit".into());
    }
    if workspace.join(INHERITED).symlink_metadata().is_ok() {
        return Err(format!("the repository holds {INHERITED}, which carries a run's artifacts"));
    }
    git(tools, workspace, &["fetch", "--no-tags", bundle.to_str().ok_or("bundle path")?, commit])?;
    // beside the checkout's index, which stays the source's
    let prefix = format!("--prefix={INHERITED}/");
    git_indexed(tools, workspace, &workspace.join(".git").join("commonty-artifacts"), &["read-tree", commit])?;
    git_indexed(tools, workspace, &workspace.join(".git").join("commonty-artifacts"), &["checkout-index", "-a", &prefix])?;
    // never a change the job's `git status` shows
    let exclude = workspace.join(".git").join("info").join("exclude");
    fs::create_dir_all(exclude.parent().ok_or("git directory")?).map_err(|e| e.to_string())?;
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exclude)
        .and_then(|mut f| writeln!(f, "/{INHERITED}/"))
        .map_err(|e| e.to_string())
}

fn bundle_output(root: &Path, file: &Path) -> Result<(), String> {
    fn append(builder: &mut tar::Builder<File>, base: &Path, dir: &Path) -> Result<(), String> {
        let mut entries = fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            // a junction or any other reparse point runner made: never followed
            if crate::runas::reparse_point(&path) {
                return Err("artifact contains a symlink or non-regular file".into());
            }
            if kind.is_dir() {
                append(builder, base, &path)?;
            } else if kind.is_file() {
                let name = path.strip_prefix(base).map_err(|e| e.to_string())?;
                // opened once, checked on the handle, read from it (runas.rs)
                let mut file = crate::runas::open_regular(&path)?;
                let mut header = tar::Header::new_gnu();
                header.set_size(file.metadata().map_err(|e| e.to_string())?.len());
                header.set_mode(0o644);
                header.set_entry_type(tar::EntryType::Regular);
                builder
                    .append_data(&mut header, name, &mut file)
                    .map_err(|e| e.to_string())?;
            } else {
                return Err("artifact contains a symlink or non-regular file".into());
            }
        }
        Ok(())
    }
    let mut builder = tar::Builder::new(File::create(file).map_err(|e| e.to_string())?);
    builder.follow_symlinks(false);
    append(&mut builder, root, root)?;
    builder.finish().map_err(|e| e.to_string())
}

fn copy_frame(path: &Path, output: &mut impl Write) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    output
        .write_all(&size.to_le_bytes())
        .map_err(|e| e.to_string())?;
    let copied = std::io::copy(&mut file, output).map_err(|e| e.to_string())?;
    if copied != size {
        return Err("guest output changed while streaming".into());
    }
    Ok(())
}

pub fn execute(
    request: &Request,
    tools: &Tools,
    source: &Path,
    root: &Path,
    mut wire: impl Write + Send,
) -> Result<(), String> {
    if tools.artifacts != root.join("artifacts") {
        return Err("guest artifact path is not the installed output directory".into());
    }
    let subject: [u8; 32] = hex::decode(&request.assignment.subject)
        .map_err(|e| e.to_string())?
        .try_into()
        .map_err(|_| "subject key length")?;
    let input: Input = verify_input(
        &request.signed_input,
        &VerifyingKey::from_bytes(&subject).map_err(|e| e.to_string())?,
    )?;
    if input.job != request.assignment.job
        || input.requirements != request.assignment.requirements
        || digest(&serde_json::to_vec(&request.signed_input).map_err(|e| e.to_string())?)
            != request.input_digest
    {
        return Err("guest input does not match admitted assignment".into());
    }
    let mut job = [0u8; 32];
    hex::decode_to_slice(&input.job, &mut job).map_err(|e| e.to_string())?;
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let bundle = root.join("source.bundle");
    if input.git_source() {
        // a public job: the box's bundle of the public repository; the commit
        // checked out by its hash is the source's integrity
        let copied = std::io::copy(
            &mut File::open(source).map_err(|e| e.to_string())?.take(request.source_length),
            &mut File::create(&bundle).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if copied != request.source_length {
            return Err("the job's bundle is short".into());
        }
    } else {
        if stream_hash(
            File::open(source)
                .map_err(|e| e.to_string())?
                .take(request.source_length),
        )? != input.source
        {
            return Err("encrypted source does not match signed manifest".into());
        }
        blob::open(
            File::open(source)
                .map_err(|e| e.to_string())?
                .take(request.source_length),
            File::create(&bundle).map_err(|e| e.to_string())?,
            &request.source_key,
            &job,
        )?;
    }
    let workspace = root.join("workspace");
    fs::create_dir(&workspace).map_err(|e| e.to_string())?;
    let artifacts = root.join("artifacts");
    fs::create_dir(&artifacts).map_err(|e| e.to_string())?;
    let homes = homes(&workspace);
    fs::create_dir(&homes).map_err(|e| e.to_string())?;
    // Windows: runner's, while they are still empty (runas.rs)
    crate::runas::prepare(&[&workspace, &artifacts, &homes])?;
    if let Some(cache) = cache_home() {
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        crate::runas::prepare(&[&cache])?;
        cache_script("start");
    }
    for (name, seed) in &tools.homes {
        match seed {
            Some(seed) => seed_home(seed, &homes.join(name))?,
            None => fs::create_dir(homes.join(name)).map_err(|e| e.to_string())?,
        }
    }
    git(tools, &workspace, &["init", "--quiet"])?;
    git(
        tools,
        &workspace,
        &[
            "fetch",
            "--no-tags",
            bundle.to_str().ok_or("bundle path")?,
            &input.revision,
        ],
    )?;
    git(
        tools,
        &workspace,
        &["checkout", "--quiet", "--detach", &input.revision],
    )?;
    // what is checked out is the signed revision, whatever the bundle held
    let head = Command::new(&tools.git)
        .env_clear()
        .envs(system_env())
        .env("PATH", &tools.path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(&workspace)
        .args(["rev-parse", "--verify", "HEAD^{commit}"])
        .output()
        .map_err(|e| e.to_string())?;
    if !head.status.success() || String::from_utf8_lossy(&head.stdout).trim() != input.revision {
        return Err("the checked-out commit is not the signed revision".into());
    }
    if let Some(commit) = input.resolved.as_ref().and_then(|r| r.artifacts.as_deref()) {
        inherit_artifacts(tools, &workspace, &bundle, commit)?;
    }
    // the engine names the repository from origin and the actor from
    // user.name (commonty_ci_workflow::context)
    if let Some(context) = &input.context {
        git(tools, &workspace, &["remote", "add", "origin", &context.origin])?;
        git(tools, &workspace, &["config", "user.name", &context.actor])?;
    }
    let log = root.join("engine.log");
    // the host hears of a failed step, and of what the job prints, at once; one
    // that does not is told by the result. A Windows guest's wire is a disk
    // the host reads once the job is over
    let live = std::sync::Mutex::new((&mut wire, Tail::default()));
    let verdict = std::thread::scope(|threads| {
        let (over, waits) = std::sync::mpsc::channel::<()>();
        if !cfg!(windows) {
            let (live, job) = (&live, &input.job);
            threads.spawn(move || {
                while waits.recv_timeout(LIVE_EVERY) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    let mut held = live.lock().unwrap_or_else(|e| e.into_inner());
                    let (wire, tail) = &mut *held;
                    if let Some(bytes) = tail.sealed(&request.output_key, job) {
                        let _ = send_live(wire, &bytes);
                    }
                }
            });
        }
        let verdict = engine::run(tools, &workspace, &input, &request.secrets, &log, &mut |early| {
            let mut held = live.lock().unwrap_or_else(|e| e.into_inner());
            match early {
                engine::Early::Failing => {
                    let _ = held.0.write_all(FAILING).and_then(|_| held.0.flush());
                }
                engine::Early::Printed(text) => held.1.push(text),
            }
        });
        drop(over);
        verdict
    })?;
    drop(live);
    if input.cache.as_ref().is_some_and(|c| c.write) {
        cache_script("save");
        #[cfg(unix)]
        // SAFETY: sync has no preconditions
        unsafe {
            libc::sync()
        };
    }
    // Windows: runner gone before SYSTEM reads what the steps left (runas.rs)
    crate::runas::seal_off(&artifacts)?;
    let archive = root.join("artifacts.tar");
    bundle_output(&artifacts, &archive)?;
    let sealed_artifacts = root.join("artifacts.sealed");
    blob::seal(
        File::open(&archive).map_err(|e| e.to_string())?,
        File::create(&sealed_artifacts).map_err(|e| e.to_string())?,
        &request.output_key,
        &blob_scope(&input.job, "artifacts"),
    )?;
    let sealed_log = root.join("log.sealed");
    blob::seal(
        File::open(&log).map_err(|e| e.to_string())?,
        File::create(&sealed_log).map_err(|e| e.to_string())?,
        &request.output_key,
        &blob_scope(&input.job, "log"),
    )?;
    let a = &request.assignment;
    let output = Output {
        job: input.job.clone(),
        assignment: a.id,
        attempt: a.attempt,
        generation: a.generation,
        box_epoch: a.box_epoch,
        input_digest: request.input_digest.clone(),
        target: input.target,
        image: request.image.clone(),
        engine_revision: ENGINE_REV.into(),
        verdict,
        artifacts: stream_hash(File::open(&sealed_artifacts).map_err(|e| e.to_string())?)?,
        log: stream_hash(File::open(&sealed_log).map_err(|e| e.to_string())?)?,
    };
    wire.write_all(b"CMTCIO01").map_err(|e| e.to_string())?;
    copy_frame(&sealed_artifacts, &mut wire)?;
    copy_frame(&sealed_log, &mut wire)?;
    let bytes = serde_json::to_vec(&output).map_err(|e| e.to_string())?;
    wire.write_all(&(bytes.len() as u32).to_le_bytes())
        .and_then(|_| wire.write_all(&bytes))
        .and_then(|_| wire.flush())
        .map_err(|e| e.to_string())
}

/// Adapter finalization called inside the job's VM workspace. Never accepts a
/// destination from the workflow; the installed guest configuration supplies it.
pub fn collect_artifacts(tools: &Tools, workspace: &Path) -> Result<(), String> {
    fn copy(source: &Path, destination: &Path) -> Result<(), String> {
        fs::create_dir_all(destination).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                copy(&entry.path(), &destination.join(entry.file_name()))?;
            } else if kind.is_file() {
                fs::copy(entry.path(), destination.join(entry.file_name()))
                    .map_err(|e| e.to_string())?;
            } else {
                return Err("artifact export contains a symlink or special file".into());
            }
        }
        Ok(())
    }
    let source = workspace.join(".commonty-ci-export");
    if !source.exists() {
        return Ok(());
    }
    if fs::symlink_metadata(&source)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("artifact export cannot be a symlink".into());
    }
    copy(&source, &tools.artifacts)
}

/// The job's last step (engine::report_step): its outputs, from the values
/// the engine evaluated into this process's environment, and its summary,
/// written into the job's artifacts. What an upload named the same is replaced.
pub fn collect_report(artifacts: &Path) -> Result<(), String> {
    use commonty_ci_workflow::report::{Report, FILE, FOLDER, MOST_SUMMARY};
    let names: Vec<String> = serde_json::from_str(&std::env::var("COMMONTY_OUTPUT_NAMES").unwrap_or_else(|_| "[]".into()))
        .map_err(|e| e.to_string())?;
    let mut report = Report::default();
    for (i, name) in names.into_iter().enumerate() {
        report.outputs.insert(name, std::env::var(format!("COMMONTY_OUTPUT_{i}")).unwrap_or_default());
    }
    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        if let Ok(file) = File::open(path) {
            let mut bytes = Vec::new();
            file.take(MOST_SUMMARY as u64).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            report.summary = String::from_utf8_lossy(&bytes).into_owned();
            while report.summary.len() > MOST_SUMMARY {
                report.summary.pop();
            }
        }
    }
    write_report(artifacts, FOLDER, FILE, &serde_json::to_vec(&report).map_err(|e| e.to_string())?)
}

/// Never through a link a step left in the folder's place
fn write_report(artifacts: &Path, folder: &str, file: &str, bytes: &[u8]) -> Result<(), String> {
    let folder = artifacts.join(folder);
    if let Ok(found) = fs::symlink_metadata(&folder) {
        if found.is_dir() {
            fs::remove_dir_all(&folder)
        } else {
            fs::remove_file(&folder)
        }
        .map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    fs::write(folder.join(file), bytes).map_err(|e| e.to_string())
}

/// The end of a running job's log, as it is followed: at most `LIVE_TEXT`
/// bytes of it, from the start of a line
#[derive(Default)]
struct Tail {
    text: String,
    cut: bool,
    changed: bool,
}
/// How often what a job prints goes to the host, when it printed anything
const LIVE_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
const LIVE_TEXT: usize = 64 << 10;

impl Tail {
    fn push(&mut self, more: &str) {
        if more.is_empty() {
            return;
        }
        self.changed = true;
        self.text.push_str(more);
        if self.text.len() > LIVE_TEXT {
            let mut from = self.text.len() - LIVE_TEXT;
            while !self.text.is_char_boundary(from) {
                from += 1;
            }
            from += self.text[from..].find('\n').map_or(0, |n| n + 1);
            self.text.drain(..from);
            self.cut = true;
        }
    }

    /// Sealed with the job's own output key, once for each change
    fn sealed(&mut self, key: &[u8; 32], job: &str) -> Option<Vec<u8>> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        commonty_ci_client::private::seal_live(key, job, &self.text, self.cut).ok()
    }
}

fn send_live(wire: &mut impl Write, sealed: &[u8]) -> std::io::Result<()> {
    wire.write_all(LIVE)?;
    wire.write_all(&(sealed.len() as u32).to_le_bytes())?;
    wire.write_all(sealed)?;
    wire.flush()
}

/// Receives ciphertext only, with bounded buffers and the admitted local spool
/// capacity. It never extracts a guest archive on the execution host.
pub fn receive(wire: impl Read, directory: &Path, capacity: u64) -> Result<Output, String> {
    receive_telling(wire, directory, capacity, &mut |_| {})
}

/// Sent before the result, when a step has already failed the job
pub const FAILING: &[u8; 8] = b"CMTCIF01";
/// Sent before the result, any number of times: the end of the log so far,
/// sealed, its length before it
pub const LIVE: &[u8; 8] = b"CMTCIL01";

/// What a host hears ahead of a job's result
pub enum Ahead<'a> {
    Failing,
    Live(&'a [u8]),
}

/// `receive`, saying what the guest reports ahead of its result
pub fn receive_telling(mut wire: impl Read, directory: &Path, capacity: u64, ahead: &mut dyn FnMut(Ahead)) -> Result<Output, String> {
    let mut magic = [0; 8];
    let mut failed = false;
    loop {
        wire.read_exact(&mut magic).map_err(|e| e.to_string())?;
        if &magic == FAILING && !failed {
            failed = true;
            ahead(Ahead::Failing);
        } else if &magic == LIVE {
            let mut bytes = [0; 4];
            wire.read_exact(&mut bytes).map_err(|e| e.to_string())?;
            let length = u32::from_le_bytes(bytes) as usize;
            if length > commonty_ci_client::private::MOST_LIVE {
                return Err("oversized live log".into());
            }
            let mut sealed = vec![0; length];
            wire.read_exact(&mut sealed).map_err(|e| e.to_string())?;
            ahead(Ahead::Live(&sealed));
        } else {
            break;
        }
    }
    if &magic != b"CMTCIO01" {
        return Err("invalid guest result stream".into());
    }
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut remaining = capacity;
    let mut hashes = Vec::new();
    for name in ["artifacts", "log"] {
        let mut bytes = [0; 8];
        wire.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        let size = u64::from_le_bytes(bytes);
        if size > remaining {
            return Err("guest output exceeds admitted spool capacity".into());
        }
        remaining -= size;
        let path = directory.join(format!("{name}.partial"));
        let mut file = File::create(&path).map_err(|e| e.to_string())?;
        if std::io::copy(&mut (&mut wire).take(size), &mut file).map_err(|e| e.to_string())? != size
        {
            return Err("truncated guest output stream".into());
        }
        file.sync_all().map_err(|e| e.to_string())?;
        let hash = stream_hash(File::open(&path).map_err(|e| e.to_string())?)?;
        let destination = directory.join(&hash);
        fs::rename(&path, &destination).map_err(|e| e.to_string())?;
        hashes.push(hash);
    }
    let mut bytes = [0; 4];
    wire.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    let length = u32::from_le_bytes(bytes) as usize;
    if length > MAX_MANIFEST {
        return Err("oversized guest report".into());
    }
    let mut bytes = vec![0; length];
    wire.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    let output: Output = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if output.artifacts != hashes[0] || output.log != hashes[1] {
        return Err("guest result digests do not match streamed output".into());
    }
    File::open(directory)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(output)
}

/// The Windows guest's side of the job's disks (vm.rs, `launch_windows`):
/// A Linux guest on Cloud Hypervisor (vm.rs, launch_ch): its request on
/// the disk named `REQUEST_SERIAL` (one `WINDOWS_REQUEST` sector giving its
/// length, then the request), its source on `SOURCE_SERIAL`'s, and its
/// result over vsock to the host. Absent the request disk, the guest is on
/// QEMU (fw_cfg and virtio-serial)
#[cfg(target_os = "linux")]
pub mod cloud_hypervisor {
    use crate::vm::{REQUEST_SERIAL, RESULT_PORT, SECTOR, SOURCE_SERIAL, WINDOWS_REQUEST};
    use std::{
        fs::File,
        io::Read,
        os::fd::{FromRawFd, OwnedFd},
        path::PathBuf,
    };

    pub fn request_disk() -> PathBuf {
        PathBuf::from(format!("/dev/disk/by-id/virtio-{REQUEST_SERIAL}"))
    }

    pub fn source_disk() -> PathBuf {
        PathBuf::from(format!("/dev/disk/by-id/virtio-{SOURCE_SERIAL}"))
    }

    /// The request, at most `cap` bytes, from a disk starting with its sector
    pub fn read_request(from: impl Read, cap: u64) -> Result<Vec<u8>, String> {
        let mut from = from.take(SECTOR + cap);
        let mut head = [0u8; SECTOR as usize];
        from.read_exact(&mut head).map_err(|e| format!("the request disk: {e}"))?;
        if &head[..8] != WINDOWS_REQUEST {
            return Err("the request disk is not one".into());
        }
        let length = u64::from_le_bytes(head[8..16].try_into().unwrap());
        if length == 0 || length > cap {
            return Err("the request is empty or too large".into());
        }
        let mut request = vec![0u8; length as usize];
        from.read_exact(&mut request).map_err(|e| format!("the request disk: {e}"))?;
        Ok(request)
    }

    /// A stream to the host's vsock port `RESULT_PORT` (CID 2)
    pub fn result_channel() -> Result<File, String> {
        #[repr(C)]
        struct SockaddrVm {
            family: libc::sa_family_t,
            reserved: u16,
            port: u32,
            cid: u32,
            flags: u8,
            zero: [u8; 3],
        }
        // SAFETY: a plain socket call; the descriptor is owned at once
        let fd = unsafe { libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
        if fd < 0 {
            return Err(format!("vsock: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: fd is a fresh descriptor of ours
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let address = SockaddrVm { family: libc::AF_VSOCK as _, reserved: 0, port: RESULT_PORT, cid: 2, flags: 0, zero: [0; 3] };
        // SAFETY: address is a valid sockaddr_vm of the size given
        let r = unsafe {
            libc::connect(
                std::os::fd::AsRawFd::as_raw_fd(&fd),
                &address as *const SockaddrVm as *const libc::sockaddr,
                std::mem::size_of::<SockaddrVm>() as libc::socklen_t,
            )
        };
        if r != 0 {
            return Err(format!("the result channel: {}", std::io::Error::last_os_error()));
        }
        Ok(File::from(fd))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_request_is_read_by_its_sector() {
            let request = br#"{"x":1}"#;
            let mut disk = vec![0u8; 512];
            disk[..8].copy_from_slice(WINDOWS_REQUEST);
            disk[8..16].copy_from_slice(&(request.len() as u64).to_le_bytes());
            disk.extend_from_slice(request);
            disk.resize(4096, 0);
            assert_eq!(read_request(&disk[..], 1 << 20).unwrap(), request);
            // too large for its cap, or not a request disk at all
            assert!(read_request(&disk[..], 3).is_err());
            let mut other = disk.clone();
            other[0] = b'X';
            assert!(read_request(&other[..], 1 << 20).is_err());
            assert!(read_request(&disk[..100], 1 << 20).is_err());
        }
    }
}

/// raw disks found by their first sector, read and written in whole
/// sectors as Windows requires of a physical drive
#[cfg(windows)]
pub mod windows {
    use crate::vm::{SECTOR, WINDOWS_OUTPUT, WINDOWS_REQUEST, WINDOWS_SOURCE};
    use std::{
        fs::{File, OpenOptions},
        io::{Read, Seek, SeekFrom, Write},
        path::{Path, PathBuf},
    };

    pub struct Disk {
        path: PathBuf,
        pub length: u64,
    }

    pub struct Disks {
        pub request: Disk,
        pub source: Disk,
        pub output: Disk,
    }

    impl Disks {
        pub fn find() -> Result<Disks, String> {
            let (mut request, mut source, mut output) = (None, None, None);
            for n in 0..32 {
                let path = PathBuf::from(format!(r"\\.\PhysicalDrive{n}"));
                let Ok(mut file) = File::open(&path) else { continue };
                let mut head = [0u8; SECTOR as usize];
                if file.read_exact(&mut head).is_err() {
                    continue;
                }
                let length = u64::from_le_bytes(head[8..16].try_into().unwrap());
                let disk = Some(Disk { path, length });
                match &head[..8] {
                    k if k == WINDOWS_REQUEST => request = disk,
                    k if k == WINDOWS_SOURCE => source = disk,
                    k if k == WINDOWS_OUTPUT => output = disk,
                    _ => {}
                }
            }
            Ok(Disks {
                request: request.ok_or("the job's request disk is missing")?,
                source: source.ok_or("the job's source disk is missing")?,
                output: output.ok_or("the job's output disk is missing")?,
            })
        }
    }

    impl Disk {
        /// what follows the first sector, `length` bytes of it
        pub fn copy_to(&self, mut to: impl Write) -> Result<(), String> {
            let mut file = File::open(&self.path).map_err(|e| e.to_string())?;
            file.seek(SeekFrom::Start(SECTOR)).map_err(|e| e.to_string())?;
            let mut left = self.length;
            let mut buffer = vec![0u8; 1 << 20];
            while left > 0 {
                let want = (left.div_ceil(SECTOR) * SECTOR).min(buffer.len() as u64) as usize;
                file.read_exact(&mut buffer[..want]).map_err(|e| e.to_string())?;
                let take = want.min(left as usize);
                to.write_all(&buffer[..take]).map_err(|e| e.to_string())?;
                left -= take as u64;
            }
            Ok(())
        }

        pub fn read_all(&self) -> Result<Vec<u8>, String> {
            let mut out = Vec::new();
            self.copy_to(&mut out)?;
            Ok(out)
        }

        pub fn copy_into(&self, path: &Path) -> Result<(), String> {
            self.copy_to(File::create(path).map_err(|e| e.to_string())?)
        }

        /// a writer from the second sector on, never past the disk's
        /// length; the last sector is padded with zeros when it is dropped
        /// through `finish`
        pub fn writer(&self) -> Result<SectorWriter, String> {
            let mut file = OpenOptions::new().write(true).open(&self.path).map_err(|e| e.to_string())?;
            file.seek(SeekFrom::Start(SECTOR)).map_err(|e| e.to_string())?;
            Ok(SectorWriter { file, buffer: Vec::with_capacity(1 << 20), left: self.length })
        }
    }

    pub struct SectorWriter {
        file: File,
        buffer: Vec<u8>,
        left: u64,
    }

    impl SectorWriter {
        fn drain(&mut self, all: bool) -> std::io::Result<()> {
            let whole = if all {
                self.buffer.resize(self.buffer.len().div_ceil(SECTOR as usize) * SECTOR as usize, 0);
                self.buffer.len()
            } else {
                self.buffer.len() / SECTOR as usize * SECTOR as usize
            };
            if whole as u64 > self.left.div_ceil(SECTOR) * SECTOR {
                return Err(std::io::Error::other("the job's output is larger than its disk"));
            }
            self.file.write_all(&self.buffer[..whole])?;
            self.left = self.left.saturating_sub(whole as u64);
            self.buffer.drain(..whole);
            Ok(())
        }

        pub fn finish(mut self) -> std::io::Result<()> {
            self.drain(true)?;
            self.file.flush()?;
            self.file.sync_all()
        }
    }

    impl Write for SectorWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.buffer.extend_from_slice(bytes);
            if self.buffer.len() >= 1 << 20 {
                self.drain(false)?;
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_home_seeded_from_the_image_leaves_the_image_alone() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("image");
        fs::create_dir_all(image.join("toolchains/stable")).unwrap();
        fs::write(image.join("settings.toml"), "default = \"stable\"").unwrap();
        fs::write(image.join("toolchains/stable/big.dll"), vec![7u8; 2 << 20]).unwrap();
        let home = dir.path().join("homes/RUSTUP_HOME");
        fs::create_dir(dir.path().join("homes")).unwrap();
        seed_home(&image, &home).unwrap();
        // the small file is the job's own: rewriting it leaves the image's
        fs::write(home.join("settings.toml"), "changed").unwrap();
        assert_eq!(fs::read_to_string(image.join("settings.toml")).unwrap(), "default = \"stable\"");
        // the large one is shared; replacing it (remove, write) leaves the image's
        assert_eq!(fs::read(home.join("toolchains/stable/big.dll")).unwrap().len(), 2 << 20);
        fs::remove_file(home.join("toolchains/stable/big.dll")).unwrap();
        fs::write(home.join("toolchains/stable/big.dll"), "new").unwrap();
        assert_eq!(fs::read(image.join("toolchains/stable/big.dll")).unwrap().len(), 2 << 20);
    }

    #[cfg(unix)]
    #[test]
    fn the_report_replaces_what_a_step_left_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let artifacts = dir.path().join("artifacts");
        fs::create_dir(&artifacts).unwrap();
        std::os::unix::fs::symlink(&outside, artifacts.join("r")).unwrap();
        write_report(&artifacts, "r", "report.json", b"{}").unwrap();
        assert!(!outside.join("report.json").exists());
        assert_eq!(fs::read(artifacts.join("r/report.json")).unwrap(), b"{}");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_image_home_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("image");
        fs::create_dir(&image).unwrap();
        std::os::unix::fs::symlink("/etc", image.join("out")).unwrap();
        assert!(seed_home(&image, &dir.path().join("home")).is_err());
    }
}

#[cfg(test)]
mod live {
    use super::*;

    #[test]
    fn the_end_of_a_log_goes_to_the_host_sealed_and_once_for_each_change() {
        let mut tail = Tail::default();
        assert!(tail.sealed(&[7; 32], "a").is_none(), "nothing printed");
        tail.push("one\n");
        let sealed = tail.sealed(&[7; 32], "a").unwrap();
        assert!(tail.sealed(&[7; 32], "a").is_none(), "sent already");
        let mut wire = Vec::new();
        send_live(&mut wire, &sealed).unwrap();
        // the wire ends before a result: what came ahead was heard all the same
        let mut heard = Vec::new();
        let dir = tempfile::tempdir().unwrap();
        assert!(receive_telling(&wire[..], dir.path(), 1 << 20, &mut |a| {
            if let Ahead::Live(b) = a {
                heard.push(commonty_ci_client::private::open_live_with(&[7; 32], "a", b).unwrap());
            }
        })
        .is_err());
        assert_eq!((heard.len(), heard[0].text.as_str(), heard[0].cut), (1, "one\n", false));
    }

    #[test]
    fn a_long_log_keeps_whole_lines_of_its_end() {
        let mut tail = Tail::default();
        for n in 0..20_000 {
            tail.push(&format!("línea {n}\n"));
        }
        assert!(tail.cut && tail.text.len() <= LIVE_TEXT);
        assert!(tail.text.starts_with("línea ") && tail.text.ends_with("línea 19999\n"));
    }
}

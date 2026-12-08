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
    let status = Command::new(&tools.git)
        .env_clear()
        .env("PATH", &tools.path)
        .env("HOME", workspace)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .current_dir(workspace)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(arguments)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("guest Git checkout failed".into())
    }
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
            if kind.is_dir() {
                append(builder, base, &path)?;
            } else if kind.is_file() {
                let name = path.strip_prefix(base).map_err(|e| e.to_string())?;
                builder
                    .append_path_with_name(&path, name)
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
    mut wire: impl Write,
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
        .env("PATH", &tools.path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(&workspace)
        .args(["rev-parse", "--verify", "HEAD^{commit}"])
        .output()
        .map_err(|e| e.to_string())?;
    if !head.status.success() || String::from_utf8_lossy(&head.stdout).trim() != input.revision {
        return Err("the checked-out commit is not the signed revision".into());
    }
    // the engine names the repository from origin and the actor from
    // user.name (commonty_ci_workflow::context)
    if let Some(context) = &input.context {
        git(tools, &workspace, &["remote", "add", "origin", &context.origin])?;
        git(tools, &workspace, &["config", "user.name", &context.actor])?;
    }
    let artifacts = root.join("artifacts");
    fs::create_dir(&artifacts).map_err(|e| e.to_string())?;
    let log = root.join("engine.log");
    let verdict = engine::run(tools, &workspace, &input, &request.secrets, &log)?;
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

/// Receives ciphertext only, with bounded buffers and the admitted local spool
/// capacity. It never extracts a guest archive on the execution host.
pub fn receive(mut wire: impl Read, directory: &Path, capacity: u64) -> Result<Output, String> {
    let mut magic = [0; 8];
    wire.read_exact(&mut magic).map_err(|e| e.to_string())?;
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

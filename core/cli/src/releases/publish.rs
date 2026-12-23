//! `commonty release`: build every box from a commit, have the admin sign it,
//! and publish it as the files of one GitHub release: the signed release and,
//! of what the boxes need, whatever no public cache has. Release files cannot
//! be in folders, so each index file names its content beside it
use super::approve::{self, Approve, Build};
use super::github::Client;
use anyhow::{bail, Context, Result};
use commonty::release::{self, Release};
use commonty::{admission, provenance, releaselog};
use commonty::FLEET;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// More than GitHub takes in one release
const MOST_FILES: usize = 1000;

#[derive(clap::Args)]
pub struct Publish {
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// The signing key: a key file, or the public half of one an agent holds
    #[arg(long)]
    key: PathBuf,
    /// Where to put the release's files. A new place if unset
    #[arg(long)]
    out: Option<PathBuf>,
    /// Stop once the files are made
    #[arg(long)]
    no_upload: bool,
    /// Do not ask before signing (tests)
    #[arg(long)]
    yes: bool,
    /// For an urgent fix: every box takes it at once (docs/design/os.md,
    /// Update order and reboots)
    #[arg(long)]
    urgent: bool,
    /// Release these, <box>=<system>, instead of building (tests)
    #[arg(long = "store-path")]
    store_paths: Vec<String>,
    /// Select a previously signed release instead of building (use rollback)
    #[arg(skip)]
    rollback_to: Option<PathBuf>,
    /// Publish a release made before with --no-upload: its folder, which may
    /// now hold its build provenance too (release.json.sigstore.json). It is
    /// checked again first; nothing is built or signed but the index and the
    /// release log's line
    #[arg(long, conflicts_with_all = ["out", "no_upload", "store_paths", "urgent"])]
    upload_from: Option<PathBuf>,
}

#[derive(clap::Args)]
pub struct Rollback {
    /// Directory holding the target's release.json and release.json.sig
    #[arg(long)]
    target: PathBuf,
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// An authorized release-signing key; account-admin delegation is not yet enabled
    #[arg(long)]
    key: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long)]
    no_upload: bool,
    #[arg(long)]
    yes: bool,
    /// Confirm data/unlock compatibility and preservation of updater security state
    #[arg(long, required = true)]
    compatible: bool,
}

pub fn rollback(args: &Rollback) -> Result<()> {
    if !args.compatible {
        bail!("verify persistent-data and unlock compatibility before rolling back");
    }
    run(&Publish {
        repo: args.repo.clone(),
        key: args.key.clone(),
        out: args.out.clone(),
        no_upload: args.no_upload,
        yes: args.yes,
        urgent: true,
        store_paths: vec![],
        rollback_to: Some(args.target.clone()),
        upload_from: None,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    release_sources: Vec<String>,
    release_caches: Vec<String>,
    release_keys: Vec<String>,
    /// every release goes into the release log (shared/releaselog.rs)
    #[serde(default)]
    release_log: bool,
    /// who may build a release CI's key signs (shared/provenance.rs)
    #[serde(default)]
    release_provenance: Option<provenance::Policy>,
    #[serde(default)]
    alerts_url: Option<String>,
}

impl Fleet {
    fn signers(&self) -> String {
        let ci = self.release_provenance.as_ref().map(|p| p.keys.clone()).unwrap_or_default();
        release::allowed_signers_with(&self.release_keys, &ci)
    }
}

/// owner/name, of an address GitHub serves a repository's newest release at
pub(super) fn github(source: &str) -> Option<&str> {
    let rest = source.strip_prefix("https://github.com/")?;
    rest.strip_suffix("/releases")
        .or_else(|| rest.strip_suffix("/releases/latest/download"))
        .filter(|r| r.split('/').count() == 2)
}

fn output(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {program}"))?;
    if !out.status.success() {
        bail!("`{program} {}` failed", args.join(" "));
    }
    Ok(String::from_utf8(out.stdout)?.trim().to_string())
}

fn nix(args: &[&str]) -> Result<String> {
    let mut all = vec!["--extra-experimental-features", "nix-command flakes"];
    all.extend(args);
    output("nix", &all)
}

/// The status and body of a page; no status at all is an error
fn fetch(url: &str, to: &Path) -> Result<u32> {
    let to = to.to_str().context("a path")?;
    let code = output(
        "curl",
        &[
            "--silent",
            "--show-error",
            "--location",
            "--header",
            release::NO_CACHE[0],
            "--header",
            release::NO_CACHE[1],
            "--max-time",
            "30",
            "--write-out",
            "%{http_code}",
            "--output",
            to,
            url,
        ],
    )?;
    code.parse().context("a status")
}

/// The release in force, if one has been published: checked as a box would
fn previous(fleet: &Fleet, work: &Path) -> Result<Option<PathBuf>> {
    let Some(source) = fleet.release_sources.first() else {
        bail!("fleet.json names nowhere releases are published (releaseSources)");
    };
    let signers = work.join("signers");
    fs::write(&signers, fleet.signers())?;
    let mut base = source.clone();
    let mut named = None;
    if release::indexed(source) {
        let index = work.join("previous-index.json");
        let url = release::index_url(source);
        // the envelope, where the index has one: its two halves never disagree
        let enveloped = work.join("previous-index.signed");
        // never a cached copy from before the last release: this one would
        // count on from it
        let have = fetch(&release::fresh(&release::signed_index_url(source)), &enveloped)? == 200;
        if have {
            let bytes = fs::read(&enveloped)?;
            let (m, sig) = release::open_envelope(&bytes).context("an index envelope with no signature")?;
            fs::write(&index, m)?;
            fs::write(work.join("previous-index.json.sig"), sig)?;
        }
        match if have { 200 } else { fetch(&release::fresh(&url), &index)? } {
            // none yet: the release marked latest, as boxes read it before the index
            404 => base = release::latest(source),
            200 => {
                let signature = work.join("previous-index.json.sig");
                if !have && fetch(&release::fresh(&format!("{url}.sig")), &signature)? != 200 {
                    bail!("the index has no signature");
                }
                let newest = release::verify_index(&fs::read(&index)?, &signature, &signers)
                    .context("the published index is not ours")?;
                newest.check(source)?;
                base = newest.base;
                named = Some(newest.counter);
            }
            other => bail!("{url} answered {other}: cannot tell what the last release was"),
        }
    }
    let message = work.join("previous.json");
    match fetch(&format!("{base}/release.json"), &message)? {
        404 => return Ok(None),
        200 => {}
        other => bail!("{base} answered {other}: cannot tell what the last release was"),
    }
    let signature = work.join("previous.json.sig");
    if fetch(&format!("{base}/release.json.sig"), &signature)? != 200 {
        bail!("the last release has no signature");
    }
    let previous = release::verify(&fs::read(&message)?, &signature, &signers)
        .context("what is published is not a release of ours")?;
    if named.is_some_and(|n| n != previous.counter) {
        bail!("the index and the release it names disagree");
    }
    Ok(Some(message))
}

fn commit(repo: &Path) -> Result<String> {
    let repo = repo.to_str().context("a path")?;
    let git = |args: &[&str]| {
        let mut all = vec!["-C", repo];
        all.extend(args);
        output("git", &all)
    };
    if !git(&["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        bail!("commit your changes first: a release is of a commit");
    }
    git(&["rev-parse", "HEAD"])
}

fn build(repo: &Path, rev: &str) -> Result<BTreeMap<String, String>> {
    let repo = fs::canonicalize(repo)?;
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(repo.join(FLEET).join("boxes")).context("reading boxes/")? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .context("a name")?;
        println!("building {name}");
        let attr = format!(
            "git+file://{}?rev={rev}#nixosConfigurations.{name}.config.system.build.toplevel",
            repo.display()
        );
        out.insert(
            name.to_string(),
            nix(&["build", "--no-link", "--print-out-paths", &attr])?,
        );
    }
    if out.is_empty() {
        bail!("there is no box to release");
    }
    Ok(out)
}

#[derive(Debug, Clone)]
struct Info {
    path: String,
    /// sha256:<nix32>, as index files write it
    hash: String,
    size: u64,
    references: Vec<String>,
}

fn closure(system: &str) -> Result<Vec<Info>> {
    let json: Value = serde_json::from_str(&nix(&["path-info", "--json", "--recursive", system])?)?;
    let entries: Vec<(String, &Value)> = match &json {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(list) => list
            .iter()
            .map(|v| Ok((v["path"].as_str().context("a path")?.to_string(), v)))
            .collect::<Result<_>>()?,
        _ => bail!("nix said something else"),
    };
    entries
        .into_iter()
        .map(|(path, v)| {
            let sri = v["narHash"].as_str().context("a hash")?;
            Ok(Info {
                path,
                hash: sri.to_string(),
                size: v["narSize"].as_u64().context("a size")?,
                references: v["references"]
                    .as_array()
                    .context("references")?
                    .iter()
                    .filter_map(|r| r.as_str().map(base_name))
                    .collect(),
            })
        })
        .collect()
}

fn base_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// The part of a store path an index file is named by
fn key(path: &str) -> String {
    base_name(path).chars().take(32).collect()
}

/// Whether one of the other caches has this very content
fn published(upstream: &[&String], info: &Info, work: &Path) -> Result<bool> {
    let page = work.join(format!("{}.upstream", key(&info.path)));
    for cache in upstream {
        let url = format!("{cache}/{}.narinfo", key(&info.path));
        if fetch(&url, &page)? == 200 {
            let text = fs::read_to_string(&page)?;
            if text.lines().any(|l| l == format!("NarHash: {}", info.hash)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Write one path's content and its index file into `out`
fn put(info: &Info, out: &Path) -> Result<()> {
    let content = format!("{}.nar.zst", info.hash.replace(':', "-"));
    let file = out.join(&content);
    let mut dump = Command::new("nix-store")
        .args(["--dump", &info.path])
        .stdout(Stdio::piped())
        .spawn()
        .context("running nix-store")?;
    let zstd = Command::new("zstd")
        .args(["--quiet", "--force", "-9", "-o"])
        .arg(&file)
        .stdin(dump.stdout.take().context("no output")?)
        .status()
        .context("running zstd")?;
    if !dump.wait()?.success() || !zstd.success() {
        bail!("packing {} failed", info.path);
    }
    let bytes = fs::read(&file)?;
    let file_hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    fs::write(
        out.join(format!("{}.narinfo", key(&info.path))),
        index(info, &content, &file_hash, bytes.len()),
    )?;
    Ok(())
}

fn index(info: &Info, content: &str, file_hash: &str, file_size: usize) -> String {
    format!(
        "StorePath: {}\nURL: {content}\nCompression: zstd\nFileHash: sha256:{file_hash}\n\
         FileSize: {file_size}\nNarHash: {}\nNarSize: {}\nReferences: {}\n",
        info.path,
        info.hash,
        info.size,
        info.references.join(" ")
    )
}

fn files(fleet: &Fleet, release: &Release, out: &Path, work: &Path) -> Result<()> {
    // every cache but the release's own already serves what it serves
    let upstream: Vec<&String> = fleet
        .release_caches
        .iter()
        .filter(|c| !fleet.release_sources.contains(c))
        .collect();
    let mut all = BTreeMap::new();
    for system in release.boxes.values() {
        for mut info in closure(&system.system)? {
            info.hash = format!(
                "sha256:{}",
                nix(&[
                    "hash",
                    "convert",
                    "--hash-algo",
                    "sha256",
                    "--to",
                    "nix32",
                    &info.hash
                ])?
            );
            all.insert(info.path.clone(), info);
        }
    }
    println!(
        "looking for which of {} paths are public already",
        all.len()
    );
    let all: Vec<Info> = all.into_values().collect();
    let ours: Vec<Info> = std::thread::scope(|scope| {
        let upstream = &upstream;
        let tries: Vec<_> = all
            .chunks(all.len().div_ceil(16).max(1))
            .map(|some| {
                scope.spawn(move || -> Result<Vec<Info>> {
                    let mut ours = Vec::new();
                    for info in some {
                        if !published(upstream, info, work)? {
                            ours.push(info.clone());
                        }
                    }
                    Ok(ours)
                })
            })
            .collect();
        let mut ours = Vec::new();
        for t in tries {
            ours.extend(t.join().map_err(|_| anyhow::anyhow!("a thread"))??);
        }
        anyhow::Ok(ours)
    })?;
    if ours.len() * 2 + 3 > MOST_FILES {
        bail!(
            "{} paths of our own are too many for one release",
            ours.len()
        );
    }
    println!("packing {} paths", ours.len());
    for info in &ours {
        put(info, out)?;
    }
    // ahead of the public caches, where both have a path
    fs::write(
        out.join("nix-cache-info"),
        "StoreDir: /nix/store\nPriority: 10\n",
    )?;
    Ok(())
}

/// A draft until every file is up and checked: only a whole release is ever
/// the newest. Run again after a failure, it uploads only what is missing
fn upload(github: &Client, repo: &str, release: &Release, out: &Path) -> Result<()> {
    let mut files = fs::read_dir(out)?
        .map(|e| Ok(e?.path()))
        .collect::<Result<Vec<_>>>()?;
    files.sort();
    github.publish(
        repo,
        &format!("v{}", release.version()),
        &release.rev,
        &format!("Release {}", release.version()),
        &format!("Built from {}", release.rev),
        &files,
    )
}

pub fn run(args: &Publish) -> Result<()> {
    let text = fs::read_to_string(args.repo.join(FLEET).join("fleet.json"))
        .context("reading fleet.json")?;
    let fleet: Fleet = serde_json::from_str(&text).context("fleet.json")?;
    let at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let home = PathBuf::from(std::env::var_os("HOME").context("no HOME")?);
    let work = home.join(".cache/commonty/releases").join(at.to_string());
    let out = args.out.clone().unwrap_or_else(|| work.join("files"));
    fs::create_dir_all(&work)?;
    if let Some(from) = &args.upload_from {
        return publish_dir(&fleet, args, from, &work);
    }
    fs::create_dir_all(&out)?;
    if fs::read_dir(&out)?.next().is_some() {
        bail!("{} is not empty", out.display());
    }

    let previous = previous(&fleet, &work)?;
    // A rollback does not ask GitHub: it re-signs only closures an earlier
    // release already carried, and that release passed the gate when it was
    // signed (docs/internal/releases.md). Its target must verify against the
    // release keys and its closures must match their signature, below.
    if let Some(target) = &args.rollback_to {
        let current = previous
            .as_ref()
            .context("there is no current release to withdraw")?;
        let current: Release = serde_json::from_slice(&fs::read(current)?)?;
        let signers = work.join("signers");
        let target = release::verify(
            &fs::read(target.join("release.json"))?,
            &target.join("release.json.sig"),
            &signers,
        )
        .context("the rollback target is not a previously signed release")?;
        let order = Release::rollback_to(&current, &target, at)?;
        // A signature is not proof that the original artifacts are still
        // available. Require the exact closure, not a rebuild of old source.
        for (name, system) in &order.boxes {
            let actual = release::closure(&system.system).with_context(|| {
                format!("restore the target's original Nix closure for {name} before rollback")
            })?;
            if &actual != system {
                bail!("the original rollback closure for {name} does not match its signature");
            }
        }
        println!(
            "withdraw {}, restore software from {} as new release {}",
            current.version(),
            target.version(),
            order.version()
        );
        println!(
            "Every affected box may restart immediately. User data is not restored or erased."
        );
        if !args.yes {
            use std::io::Write;
            print!("Type {} to sign the rollback: ", order.version());
            std::io::stdout().flush()?;
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            if line.trim() != order.version() {
                bail!("nothing is signed");
            }
        }
        approve::sign(&out, &args.key, &order)?;
    } else {
        let rev = commit(&args.repo)?;
        // before building: a commit GitHub has not passed is never released
        super::checks::passed(&rev)?;
        // nor, for everyone's sake, one while a box of the fleet is off: boxes
        // of two releases run side by side until it is back. Urgent ones go,
        // and the train asks by itself (release.yml)
        if !args.urgent && !args.no_upload {
            let asked = crate::fleet::unlock::Signed { key: args.key.clone(), repo: args.repo.clone(), url: None };
            let silent = crate::fleet::alerts::silent(&asked).context("asking whether every box is up")?;
            if !silent.is_empty() {
                bail!("not reporting: {}. Bring it back first, or release with --urgent", silent.join(", "));
            }
        }
        let systems = if args.store_paths.is_empty() {
            build(&args.repo, &rev)?
        } else {
            args.store_paths
                .iter()
                .map(|p| {
                    let (name, path) = p.split_once('=').context("say <box>=<system>")?;
                    Ok((name.to_string(), path.to_string()))
                })
                .collect::<Result<_>>()?
        };
        let boxes = systems
            .iter()
            .map(|(name, path)| Ok((name.clone(), release::closure(path)?)))
            .collect::<Result<_>>()?;
        let built = work.join("build.json");
        fs::write(&built, serde_json::to_vec(&Build { rev, boxes })?)?;

        approve::approve(&Approve {
            previous,
            builds: vec![built],
            // until two admin boxes build, this machine's word is all there is
            one_builder: true,
            out: out.clone(),
            key: args.key.clone(),
            repo: args.repo.clone(),
            yes: args.yes,
            urgent: args.urgent,
        })?;
    }
    let signed: Release = serde_json::from_slice(&fs::read(out.join("release.json"))?)?;
    files(&fleet, &signed, &out, &work)?;
    if args.no_upload || github(fleet.release_sources.first().context("no releaseSources")?).is_none() {
        println!("release {} is in {}", signed.version(), out.display());
        println!("publish it with: commonty release --key <key> --upload-from {}", out.display());
        return Ok(());
    }
    publish_dir(&fleet, args, &out, &work)
}

/// The public half of `key`: a key file's, or the file itself when it is one
fn public_half(key: &Path) -> Result<String> {
    let text = fs::read_to_string(key).unwrap_or_default();
    if text.starts_with("ssh-") || text.starts_with("ecdsa-") || text.starts_with("sk-") {
        return Ok(text.trim().to_string());
    }
    output("ssh-keygen", &["-y", "-f", key.to_str().context("a path")?])
}

/// Upload a made release: its files, the release log's new line, then the
/// index; then the admin is told (alerts). A release CI's key signed goes out
/// only with build provenance that holds, as boxes will check it
fn publish_dir(fleet: &Fleet, args: &Publish, out: &Path, work: &Path) -> Result<()> {
    let signers = work.join("signers");
    fs::write(&signers, fleet.signers())?;
    let message = fs::read(out.join("release.json")).context("the folder holds no release.json")?;
    let signed = release::verify(&message, &out.join("release.json.sig"), &signers)
        .context("the folder's release is not signed by a release key")?;
    let by = release::signed_as(&message, &out.join("release.json.sig"), &signers, release::NAMESPACE)?;
    let public = public_half(&args.key)?;
    let key_is_ci = fleet
        .release_provenance
        .as_ref()
        .is_some_and(|p| p.keys.iter().any(|k| k.split_whitespace().take(2).eq(public.split_whitespace().take(2))));
    if by == release::CI_SIGNER || key_is_ci {
        let policy = fleet.release_provenance.as_ref().context("CI's key, and fleet.json has no releaseProvenance")?;
        let bundle = fs::read(out.join(admission::PROVENANCE))
            .context("a release signed with CI's key needs its build provenance beside it (release.json.sigstore.json)")?;
        let digest: [u8; 32] = Sha256::digest(&message).into();
        provenance::verify(&bundle, &digest, &signed.rev, policy).context("its build provenance does not hold: nothing is published")?;
        println!("build provenance holds: {} on {} built {}", policy.workflow, policy.git_ref, signed.rev);
    }
    let source = fleet.release_sources.first().context("no releaseSources")?;
    let repo = github(source).context("releases are published to GitHub only")?;
    let index = release::indexed(source).then(|| sign_index(source, &signed, &args.key, work)).transpose()?;
    let github = Client::from_env()?;
    upload(&github, repo, &signed, out)?;
    if fleet.release_log {
        let line = log_line(source, &signed, &message, &args.key, &signers, work)?;
        if !line.is_empty() {
            github.replace(repo, release::INDEX_TAG, &[line_file(work, &line)?])?;
            println!("release {} is in the release log", signed.version());
        }
    }
    // only once the release is whole: the index is what boxes follow
    if let Some(index) = &index {
        upload_index(&github, repo, index)?;
    }
    println!("release {} is published", signed.version());
    if let Some(alerts) = &fleet.alerts_url {
        // CI's release is announced with the release train's own GitHub token
        let oidc = (by == release::CI_SIGNER || key_is_ci).then(github_token).transpose()?;
        notice(alerts, out, oidc.as_deref()).context("the release is out, but the admin was not told")?;
    }
    Ok(())
}

/// The running workflow's GitHub OIDC token for the alerts service: never
/// printed, never on a command line
fn github_token() -> Result<String> {
    let url = std::env::var("ACTIONS_ID_TOKEN_REQUEST_URL")
        .context("CI's release is announced from the release train only (no GitHub token here)")?;
    let bearer = std::env::var("ACTIONS_ID_TOKEN_REQUEST_TOKEN").context("no GitHub token request token")?;
    let config = format!("header = \"Authorization: Bearer {bearer}\"\nurl = \"{url}&audience=commonty-alerts\"\n");
    let mut curl = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--max-time", "30", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running curl")?;
    use std::io::Write as _;
    curl.stdin.take().context("no stdin")?.write_all(config.as_bytes())?;
    let out = curl.wait_with_output()?;
    if !out.status.success() {
        bail!("GitHub gave no token");
    }
    let answer: Value = serde_json::from_slice(&out.stdout).context("GitHub's token answer")?;
    answer["value"].as_str().map(String::from).context("GitHub's answer holds no token")
}

/// The release log as published, checked, and the new line for this release
fn log_line(source: &str, signed: &Release, message: &[u8], key: &Path, signers: &Path, work: &Path) -> Result<String> {
    let file = work.join(releaselog::LOG);
    let text = match fetch(&release::fresh(&admission::log_url(source)), &file)? {
        200 => fs::read_to_string(&file)?,
        404 => String::new(),
        other => bail!("the release log answered {other}"),
    };
    let lines = releaselog::parse(&text)?;
    releaselog::check_signatures(&lines, 0, signers, work)?;
    let line = releaselog::append(&lines, signed.counter, message, &signed.rev, signed.created, key, work)?;
    Ok(if line.is_empty() { line } else { text + &line })
}

fn line_file(work: &Path, text: &str) -> Result<PathBuf> {
    let dir = work.join("log");
    fs::create_dir_all(&dir)?;
    let file = dir.join(releaselog::LOG);
    fs::write(&file, text)?;
    Ok(file)
}

/// The alerts service mails the admin once for each release it is shown,
/// signed, before any box's window (workers/alerts, /v1/release)
fn notice(alerts: &str, out: &Path, oidc: Option<&str>) -> Result<()> {
    let mut body = serde_json::json!({
        "release": fs::read_to_string(out.join("release.json"))?,
        "signature": fs::read_to_string(out.join("release.json.sig"))?,
    });
    if let Some(token) = oidc {
        body["oidc"] = token.into();
    }
    // the token is in it: a file only this user reads, beside the release
    let file = out.parent().unwrap_or(out).join("notice.json");
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = fs::remove_file(&file);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)?
            .write_all(body.to_string().as_bytes())?;
    }
    let code = output(
        "curl",
        &[
            "--silent", "--show-error", "--max-time", "60", "--output", "/dev/null",
            "--write-out", "%{http_code}", "--header", "Content-Type: application/json",
            "--data-binary", &format!("@{}", file.display()), &format!("{alerts}/v1/release"),
        ],
    )?;
    let _ = fs::remove_file(&file);
    if code != "200" {
        bail!("{alerts}/v1/release answered {code}");
    }
    println!("the admin is told of the release");
    Ok(())
}

/// os.json and its signature, naming this release as the newest
fn sign_index(source: &str, signed: &Release, key: &Path, work: &Path) -> Result<PathBuf> {
    let dir = work.join("index");
    fs::create_dir_all(&dir)?;
    let file = dir.join(release::OS_INDEX);
    let newest = release::Newest::os(source, signed.counter);
    fs::write(&file, serde_json::to_string_pretty(&newest)? + "\n")?;
    let status = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-n", release::INDEX_NAMESPACE, "-f"])
        .arg(key)
        .arg(&file)
        .status()
        .context("running ssh-keygen")?;
    if !status.success() {
        bail!("signing the index failed");
    }
    // the same two as one file, which no cache can split
    let signature = fs::read(format!("{}.sig", file.display()))?;
    fs::write(dir.join(release::OS_SIGNED), release::envelope(&fs::read(&file)?, &signature))?;
    Ok(file)
}

/// Into the release tagged `index`, made the first time and never "latest".
/// The envelope first, whole in one file; then the pair agents from before it
/// read, the signature after the file: one of those that reads between the
/// two finds they do not match, and asks again shortly
fn upload_index(github: &Client, repo: &str, index: &Path) -> Result<()> {
    let signature = PathBuf::from(format!("{}.sig", index.display()));
    let enveloped = index.with_file_name(release::OS_SIGNED);
    github.replace(repo, release::INDEX_TAG, &[enveloped, index.to_path_buf(), signature])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_github_release_address_is_uploaded_to() {
        assert_eq!(
            github("https://github.com/a/b/releases/latest/download"),
            Some("a/b")
        );
        assert_eq!(github("https://github.com/a/b/releases"), Some("a/b"));
        for other in [
            "https://github.com/a/releases/latest/download",
            "https://example.com/a/b/releases/latest/download",
            "https://github.com/a/b",
        ] {
            assert_eq!(github(other), None, "{other}");
        }
    }

    #[test]
    fn an_index_names_its_content_beside_it() {
        let info = Info {
            path: "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-x".into(),
            hash: "sha256:abc".into(),
            size: 5,
            references: vec![base_name("/nix/store/aaa-y")],
        };
        assert_eq!(key(&info.path), "0123456789abcdfghijklmnpqrsvwxyz");
        let text = index(&info, "sha256-abc.nar.zst", "ff", 3);
        assert!(text.contains("\nURL: sha256-abc.nar.zst\n"), "{text}");
        assert!(text.contains("\nReferences: aaa-y\n"), "{text}");
    }
}

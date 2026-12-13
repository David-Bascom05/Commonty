//! A release: for each box, the system it should run and a digest of
//! everything that system is made of. One file, signed by the admin's key,
//! with a counter that only goes up.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// What an SSH signature is for: a signature made for anything else is no
/// signature of a release
pub const NAMESPACE: &str = "commonty-release";
/// The signed note of which release is the newest: never taken for a release
pub const INDEX_NAMESPACE: &str = "commonty-release-index";
const SIGNER: &str = "admin";
/// The GitHub release whose files say which release of each kind is newest
pub const INDEX_TAG: &str = "index";
pub const OS_INDEX: &str = "os.json";
/// The index and its signature in one file (`envelope`): one download, so a
/// cache can never hand out the new index with the old signature or the
/// other way round. `os.json` and `os.json.sig` stay beside it for agents
/// from before it (docs/internal/releases.md)
pub const OS_SIGNED: &str = "os.signed";
const ARMOUR: &[u8] = b"-----BEGIN SSH SIGNATURE-----";
/// An index and its signature are a few hundred bytes
pub const MOST_INDEX: u64 = 64 * 1024;
/// A release lists each box's system: far less than this
pub const MOST_RELEASE: u64 = 1_000_000;
/// Version 3 adds independent validation evidence to the preserved security
/// boundary. Version 2 preserves the authorization high-water mark and withdrawals and
/// refuses rollback across release-signing trust changes. Unknown versions
/// require a newer agent.
pub const UPDATE_STATE_PROTOCOL: u32 = 3;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Release {
    /// Independent validation evidence; release signatures cannot replace it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation: Option<serde_json::Value>,
    pub counter: u64,
    /// the commit of the fleet's repository it was built from
    pub rev: String,
    /// seconds since 1970: no box's clock may be behind it
    pub created: u64,
    pub boxes: BTreeMap<String, System>,
    /// the release's first wave, which takes it at once; the other boxes
    /// follow in waves a day apart (workers/alerts). Empty in releases made
    /// before it
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// every box at once, for an urgent fix
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub urgent: bool,
    /// A fresh release selecting older, previously signed software. Its own
    /// counter still increases: a rollback is never permission to replay an
    /// old manifest or lower the box's update history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback: Option<Rollback>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rollback {
    pub withdrawn: u64,
    pub target: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct System {
    /// the store path of the system
    pub system: String,
    /// of every path in its closure and that path's contents
    pub closure: String,
    /// the closure's size unpacked
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_state_protocol: Option<u32>,
    /// Digest of the release-signing trust in the original image. Rollback
    /// must not restore a revoked release key with the older software.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_signers: Option<String>,
    /// Digest of the installed repository-defined service contracts. The
    /// signed OS descriptor binds scheduler contracts to the software closure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_contracts: Option<String>,
    /// Installed independent CI policy. Rollback must preserve its trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation_policy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_capabilities: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_architecture: Option<String>,
}

impl Release {
    pub fn validation_candidate(&self) -> Result<commonty_ci_evidence::Candidate> {
        let artifacts = self.boxes.iter().map(|(name, system)| {
            Ok((format!("os/{name}"), commonty_ci_evidence::canonical_digest(system).map_err(anyhow::Error::msg)?))
        }).collect::<Result<BTreeMap<_,_>>>()?;
        Ok(commonty_ci_evidence::Candidate { revision:self.rev.clone(), artifacts })
    }

    /// Policy comes from already-installed trust, never the proposed release.
    pub fn check_validation(&self, policy_path: &Path) -> Result<()> {
        let policy:commonty_ci_evidence::Policy = serde_json::from_slice(
            &fs::read(policy_path).context("reading independently pinned validation policy")?)?;
        let evidence:commonty_ci_evidence::Bundle = serde_json::from_value(
            self.validation.clone().context("release lacks required validation evidence")?)?;
        commonty_ci_evidence::verify_bundle(&evidence, &policy, &self.validation_candidate()?)
            .map_err(anyhow::Error::msg)
    }

    pub fn check_rollback(&self) -> Result<()> {
        if let Some(r) = &self.rollback {
            if !commonty_updates_core::rollback_allowed(
                r.target,
                r.withdrawn,
                self.counter,
                self.urgent,
                true,
                true,
            ) {
                bail!("a rollback must be urgent and order target < withdrawn < release");
            }
            if self.boxes.is_empty()
                || self
                    .boxes
                    .values()
                    .any(|s| s.update_state_protocol != Some(UPDATE_STATE_PROTOCOL))
            {
                bail!("the rollback target must preserve the supported updater security-state protocol");
            }
            if self.boxes.values().any(|s| {
                s.release_signers
                    .as_ref()
                    .is_none_or(|h| h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()))
            }) {
                bail!("a rollback must bind the original release-signing trust");
            }
        }
        Ok(())
    }

    /// Construct an order only after both input releases' signatures have
    /// been checked. A new box absent from the target cannot be silently
    /// left running the withdrawn release.
    pub fn rollback_to(current: &Release, target: &Release, created: u64) -> Result<Release> {
        current.check_rollback()?;
        target.check_rollback()?;
        if target.counter >= current.counter {
            bail!("the rollback target must precede the current release");
        }
        if created < current.created {
            bail!("the clock is behind the current release");
        }
        if current.boxes.is_empty() || current.boxes.keys().any(|n| !target.boxes.contains_key(n)) {
            bail!("the target must contain every box in the current release");
        }
        for (name, system) in &current.boxes {
            if system.release_signers.is_none()
                || system.release_signers != target.boxes[name].release_signers
                || system.validation_policy.is_none()
                || system.validation_policy != target.boxes[name].validation_policy
            {
                bail!("rollback cannot change release-signing trust for {name}; use a new forward release");
            }
        }
        let order = Release {
            validation: None,
            counter: commonty_updates_core::next_counter(current.counter)
                .context("release counter exhausted")?,
            rev: target.rev.clone(),
            created,
            boxes: current
                .boxes
                .keys()
                .map(|n| (n.clone(), target.boxes[n].clone()))
                .collect(),
            order: current.order.clone(),
            urgent: true,
            rollback: Some(Rollback {
                withdrawn: current.counter,
                target: target.counter,
            }),
        };
        order.check_rollback()?;
        Ok(order)
    }
    /// How people are told which release it is; boxes compare the counter
    pub fn version(&self) -> String {
        format!("0.{}", self.counter)
    }
}

/// The newest OS release, as `os.json` in the release tagged `index` names
/// it. Release files are plain downloads, unlike GitHub's API, which limits
/// how often a house may ask
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Newest {
    pub kind: String,
    pub counter: u64,
    pub tag: String,
    /// where that release's files are
    pub base: String,
}

/// A source published as tagged releases with an index: an address ending
/// in `/releases`, as `https://github.com/<owner>/<repo>/releases`. Any
/// other source serves `release.json` itself
pub fn indexed(source: &str) -> bool {
    source.ends_with("/releases")
}

pub fn index_url(source: &str) -> String {
    format!("{source}/download/{INDEX_TAG}/{OS_INDEX}")
}

pub fn signed_index_url(source: &str) -> String {
    format!("{source}/download/{INDEX_TAG}/{OS_SIGNED}")
}

/// `url` with a query no reader has asked for before. The index is one file
/// replaced in place at every release: GitHub's asset CDN keeps the old
/// copy under its address for a while, and a box asking seconds after a
/// release was handed the one before it. An address of its own misses every
/// cache; GitHub ignores the query
pub fn fresh(url: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = ASKED.fetch_add(1, Ordering::Relaxed);
    format!("{url}?fresh={nanos}-{}-{n}", std::process::id())
}

/// What every download asks of caches between: the file as it is now
pub const NO_CACHE: [&str; 2] = ["Cache-Control: no-cache", "Pragma: no-cache"];

/// An index and its SSH signature as one file: the index's bytes exactly,
/// then the signature's armour
pub fn envelope(message: &[u8], signature: &[u8]) -> Vec<u8> {
    [message, signature].concat()
}

/// The index and the signature an envelope holds; None when it holds no
/// signature, or one that does not run to its end
pub fn open_envelope(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = bytes.windows(ARMOUR.len()).position(|w| w == ARMOUR)?;
    let (message, signature) = bytes.split_at(at);
    let tail = std::str::from_utf8(signature).ok()?.trim_end();
    tail.ends_with("-----END SSH SIGNATURE-----").then_some((message, signature))
}

/// What a check of a signature found: no release key signed exactly this.
/// A cache serving an index or release beside an older signature looks the
/// same, so the agent asks again shortly (`retrying`)
#[derive(Debug)]
pub struct NotSigned;

impl std::fmt::Display for NotSigned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not signed by a release key")
    }
}

impl std::error::Error for NotSigned {}

pub fn not_signed(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<NotSigned>())
}

/// How long the agent waits before asking again after a signature that did
/// not check out, a few minutes in all
pub const SIGNATURE_RETRIES: [std::time::Duration; 3] = [
    std::time::Duration::from_secs(15),
    std::time::Duration::from_secs(45),
    std::time::Duration::from_secs(120),
];

/// `f`, again after each of `waits` while what it fetched was not signed;
/// any other failure, or the last one, is the answer
pub fn retrying<T>(
    waits: &[std::time::Duration],
    sleep: impl Fn(std::time::Duration),
    mut f: impl FnMut() -> Result<T>,
) -> Result<T> {
    let mut waits = waits.iter();
    loop {
        match f() {
            Err(e) if not_signed(&e) => match waits.next() {
                Some(w) => {
                    println!("{e:#}: asking again in {}s", w.as_secs());
                    sleep(*w);
                }
                None => return Err(e),
            },
            other => return other,
        }
    }
}

pub fn tag(counter: u64) -> String {
    format!("v0.{counter}")
}

pub fn base(source: &str, tag: &str) -> String {
    format!("{source}/download/{tag}")
}

/// What boxes on the agent before the index read: the release GitHub marks
/// "latest". Kept until no box runs that agent (docs/internal/releases.md)
pub fn latest(source: &str) -> String {
    format!("{source}/latest/download")
}

impl Newest {
    pub fn os(source: &str, counter: u64) -> Newest {
        let tag = tag(counter);
        Newest {
            kind: "os".into(),
            counter,
            base: base(source, &tag),
            tag,
        }
    }

    /// Only the note `os` would write for this source: the address is never
    /// taken from the file
    pub fn check(&self, source: &str) -> Result<()> {
        if *self != Newest::os(source, self.counter) {
            bail!("the index does not name an OS release of {source}");
        }
        Ok(())
    }
}

/// Check `signature` over exactly `message` against the signers' public keys,
/// then read it. Nothing in an unchecked file is looked at.
pub fn verify(message: &[u8], signature: &Path, signers: &Path) -> Result<Release> {
    verified(message, signature, signers, NAMESPACE)?;
    let release: Release =
        serde_json::from_slice(message).context("a signed file that is not a release")?;
    release.check_rollback()?;
    Ok(release)
}

/// The same for an index, under its own namespace
pub fn verify_index(message: &[u8], signature: &Path, signers: &Path) -> Result<Newest> {
    verified(message, signature, signers, INDEX_NAMESPACE)?;
    serde_json::from_slice(message).context("a signed file that is not an index")
}

fn verified(message: &[u8], signature: &Path, signers: &Path, namespace: &str) -> Result<()> {
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-I", SIGNER, "-n", namespace])
        .arg("-f")
        .arg(signers)
        .arg("-s")
        .arg(signature)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("running ssh-keygen")?;
    // a refusal can close the pipe before it has been written
    let _ = child.stdin.take().context("no stdin")?.write_all(message);
    if !child.wait()?.success() {
        return Err(NotSigned.into());
    }
    Ok(())
}

/// Where a source's newest release is, and its counter when an index said
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub base: String,
    pub counter: Option<u64>,
}

/// Find where `source` keeps its newest release. `get` downloads a URL to a
/// file; `kept` is the release this box keeps: an index naming an older one
/// is refused, never followed back
pub fn locate(
    source: &str,
    kept: Option<u64>,
    get: impl Fn(&str, &Path, u64) -> Result<()>,
    work: &Path,
    signers: &Path,
) -> Result<Place> {
    if !indexed(source) {
        return Ok(Place {
            base: source.into(),
            counter: None,
        });
    }
    let message = work.join("index.json");
    let signature = work.join("index.json.sig");
    let enveloped = work.join("index.signed");
    // the index and its signature in one file; the pair where the source has
    // no envelope yet (published before it)
    let got = match get(&fresh(&signed_index_url(source)), &enveloped, MOST_INDEX) {
        Ok(()) => {
            let bytes = fs::read(&enveloped)?;
            let (m, s) = open_envelope(&bytes).context("an index envelope with no signature")?;
            fs::write(&message, m)?;
            fs::write(&signature, s)?;
            Ok(())
        }
        Err(_) => {
            let url = index_url(source);
            get(&fresh(&url), &message, MOST_INDEX)
                .and_then(|()| get(&fresh(&format!("{url}.sig")), &signature, MOST_INDEX))
        }
    };
    if let Err(why) = got {
        // until every box reads the index (docs/internal/releases.md)
        println!("{source}: no index ({why:#}); trying the release marked latest");
        return Ok(Place {
            base: latest(source),
            counter: None,
        });
    }
    let newest = verify_index(&fs::read(&message)?, &signature, signers)?;
    newest.check(source)?;
    if let Some(kept) = kept.filter(|k| newest.counter < *k) {
        bail!(
            "the index names release {}, older than {kept} which this box keeps: refused",
            newest.counter
        );
    }
    Ok(Place {
        base: newest.base,
        counter: Some(newest.counter),
    })
}

/// The release at `place`, signed, and the one the index named
pub fn fetch_at(
    place: &Place,
    get: impl Fn(&str, &Path, u64) -> Result<()>,
    work: &Path,
    signers: &Path,
) -> Result<Release> {
    let message = work.join("fetched.json");
    let signature = work.join("fetched.json.sig");
    get(
        &format!("{}/release.json", place.base),
        &message,
        MOST_RELEASE,
    )?;
    get(
        &format!("{}/release.json.sig", place.base),
        &signature,
        MOST_INDEX,
    )?;
    let release = verify(&fs::read(&message)?, &signature, signers)?;
    if place.counter.is_some_and(|c| c != release.counter) {
        bail!("the index and the release it names disagree");
    }
    Ok(release)
}

/// Download `url` to `to`, refused once it says or turns out to be more than
/// `most` bytes: curl stops the transfer there rather than taking it all
pub fn download(url: &str, to: &Path, most: u64) -> Result<()> {
    let status = Command::new("curl")
        .args(curl_args(url, to, most))
        .status()
        .context("running curl")?;
    if !status.success() {
        let _ = fs::remove_file(to);
        bail!("{url}: download failed ({status})");
    }
    if fs::metadata(to)?.len() > most {
        let _ = fs::remove_file(to);
        bail!("{url}: more than {most} bytes");
    }
    Ok(())
}

fn curl_args(url: &str, to: &Path, most: u64) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = ["--silent", "--show-error", "--fail", "--location"]
        .into_iter()
        .map(Into::into)
        .collect();
    for header in NO_CACHE {
        args.extend(["--header".into(), header.into()]);
    }
    args.extend(["--max-time".into(), "30".into(), "--max-filesize".into()]);
    args.push(most.to_string().into());
    args.extend(["--output".into(), to.as_os_str().to_owned(), url.into()]);
    args
}

/// The line `ssh-keygen -Y verify` wants for each public key
pub fn allowed_signers(keys: &[String]) -> String {
    keys.iter()
        .map(|k| format!("{SIGNER} namespaces=\"{NAMESPACE},{INDEX_NAMESPACE}\" {k}\n"))
        .collect()
}

/// A system's closure as nix has it here: the digest of every path with the
/// hash of its contents, and the total size
pub fn closure(system: &str) -> Result<System> {
    let output = Command::new("nix")
        .args(["--extra-experimental-features", "nix-command"])
        .args(["path-info", "--recursive", "--json", system])
        .stderr(Stdio::inherit())
        .output()
        .context("running nix path-info")?;
    if !output.status.success() {
        bail!("nix does not have the whole of {system}");
    }
    let (closure, bytes) = digest(&serde_json::from_slice(&output.stdout)?)?;
    let control = match fs::read(Path::new(system).join("etc/commonty-control/config.json")) {
        Ok(bytes) => Some(serde_json::from_slice::<serde_json::Value>(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let control_capabilities = control
        .as_ref()
        .map(|v| {
            serde_json::from_value::<Vec<String>>(
                v.get("capabilities")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null),
            )
        })
        .transpose()?;
    let control_architecture = control
        .as_ref()
        .map(|v| {
            serde_json::from_value::<String>(
                v.get("architecture")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null),
            )
        })
        .transpose()?;
    Ok(System {
        control_capabilities,
        control_architecture,
        system: system.into(),
        closure,
        bytes,
        update_state_protocol: update_state_protocol(Path::new(system))?,
        service_contracts: match fs::read(Path::new(system).join("etc/commonty-control/contracts.json")) {
            Ok(bytes) => Some(signers_digest(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        },
        validation_policy: match fs::read(Path::new(system).join("etc/commonty-ci/release-policy.json")) {
            Ok(bytes) => Some(signers_digest(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        },
        release_signers: match fs::read(Path::new(system).join("etc/commonty/release-signers")) {
            Ok(bytes) => Some(signers_digest(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        },
    })
}

pub fn signers_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

fn update_state_protocol(system: &Path) -> Result<Option<u32>> {
    match fs::read_to_string(system.join("etc/commonty/update-state-protocol")) {
        Ok(s) => Ok(Some(
            s.trim()
                .parse()
                .context("invalid updater security-state protocol")?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// `nix path-info --json` is a map by path in current versions, a list before
fn digest(info: &serde_json::Value) -> Result<(String, u64)> {
    let entries: Vec<(&str, &serde_json::Value)> = match info {
        serde_json::Value::Object(map) => map.iter().map(|(k, v)| (k.as_str(), v)).collect(),
        serde_json::Value::Array(list) => list
            .iter()
            .map(|v| Ok((v["path"].as_str().context("a path")?, v)))
            .collect::<Result<_>>()?,
        _ => bail!("nix path-info answered something else"),
    };
    let mut lines = BTreeMap::new();
    let mut bytes = 0;
    for (path, entry) in entries {
        let hash = entry["narHash"]
            .as_str()
            .with_context(|| format!("{path} has no hash"))?;
        bytes += entry["narSize"].as_u64().context("a size")?;
        lines.insert(path, hash);
    }
    let mut sha = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running sha256sum")?;
    {
        let mut input = sha.stdin.take().context("no stdin")?;
        for (path, hash) in &lines {
            writeln!(input, "{path} {hash}")?;
        }
    }
    let out = String::from_utf8(sha.wait_with_output()?.stdout)?;
    let sum = out.split_whitespace().next().context("no digest")?;
    Ok((sum.to_string(), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_digest_is_of_paths_and_contents_in_any_order_and_either_form() {
        let map = json!({
            "/nix/store/b": {"narHash": "sha256-2", "narSize": 2},
            "/nix/store/a": {"narHash": "sha256-1", "narSize": 1},
        });
        let list = json!([
            {"path": "/nix/store/a", "narHash": "sha256-1", "narSize": 1},
            {"path": "/nix/store/b", "narHash": "sha256-2", "narSize": 2},
        ]);
        assert_eq!(digest(&map).unwrap(), digest(&list).unwrap());
        assert_eq!(digest(&map).unwrap().1, 3);
        let other = json!({
            "/nix/store/b": {"narHash": "sha256-other", "narSize": 2},
            "/nix/store/a": {"narHash": "sha256-1", "narSize": 1},
        });
        assert_ne!(digest(&map).unwrap().0, digest(&other).unwrap().0);
    }

    #[test]
    fn signers_are_held_to_releases() {
        let out = allowed_signers(&["ssh-ed25519 AAAA one".into()]);
        assert_eq!(
            out,
            "admin namespaces=\"commonty-release,commonty-release-index\" ssh-ed25519 AAAA one\n"
        );
    }

    #[test]
    fn an_index_names_a_release_where_its_source_keeps_it() {
        let source = "https://github.com/o/r/releases";
        assert!(indexed(source));
        assert!(!indexed("http://192.168.1.250"));
        assert!(!indexed(&latest(source)));
        assert_eq!(
            index_url(source),
            "https://github.com/o/r/releases/download/index/os.json"
        );
        let n = Newest::os(source, 7);
        assert_eq!(n.tag, "v0.7");
        assert_eq!(n.base, "https://github.com/o/r/releases/download/v0.7");
        n.check(source).unwrap();
        for bad in [
            Newest {
                base: "https://evil.example/v0.7".into(),
                ..n.clone()
            },
            Newest {
                base: "https://github.com/o/other/releases/download/v0.7".into(),
                ..n.clone()
            },
            Newest {
                tag: "v0.8".into(),
                ..n.clone()
            },
            Newest {
                tag: "app-v0.7".into(),
                base: base(source, "app-v0.7"),
                ..n.clone()
            },
            Newest {
                kind: "app".into(),
                ..n.clone()
            },
        ] {
            assert!(bad.check(source).is_err(), "{bad:?}");
        }
        assert!(n.check("https://github.com/o/other/releases").is_err());
        // a release is not an index, nor the other way round
        assert!(serde_json::from_str::<Newest>(
            r#"{"counter":7,"rev":"x","created":1,"boxes":{}}"#
        )
        .is_err());
        let extra = r#"{"kind":"os","counter":7,"tag":"v0.7","base":"b","more":1}"#;
        assert!(serde_json::from_str::<Newest>(extra).is_err());
    }

    /// A key, its signers file, and somewhere to work, in a folder of the test's own
    struct Keys {
        dir: std::path::PathBuf,
    }

    impl Keys {
        fn new(test: &str) -> Keys {
            let dir = std::env::temp_dir().join(format!("commonty-{}-{test}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            for name in ["key", "stranger"] {
                let _ = fs::remove_file(dir.join(name));
                let _ = fs::remove_file(dir.join(format!("{name}.pub")));
                let made = Command::new("ssh-keygen")
                    .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                    .arg(dir.join(name))
                    .status()
                    .unwrap();
                assert!(made.success());
            }
            let public = fs::read_to_string(dir.join("key.pub")).unwrap();
            fs::write(
                dir.join("signers"),
                allowed_signers(&[public.trim().into()]),
            )
            .unwrap();
            Keys { dir }
        }

        fn sign(&self, key: &str, namespace: &str, message: &[u8]) -> Vec<u8> {
            let file = self.dir.join("to-sign");
            fs::write(&file, message).unwrap();
            let _ = fs::remove_file(self.dir.join("to-sign.sig"));
            let signed = Command::new("ssh-keygen")
                .args(["-q", "-Y", "sign", "-n", namespace, "-f"])
                .arg(self.dir.join(key))
                .arg(&file)
                .status()
                .unwrap();
            assert!(signed.success());
            fs::read(self.dir.join("to-sign.sig")).unwrap()
        }
    }

    impl Drop for Keys {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    type Served = std::collections::HashMap<String, Vec<u8>>;

    /// GitHub: the query a reader adds changes nothing it serves
    fn serve(files: &Served) -> impl Fn(&str, &Path, u64) -> Result<()> + '_ {
        move |url, to, most| {
            let path = url.split('?').next().unwrap();
            let body = files.get(path).with_context(|| format!("404 {url}"))?;
            assert!(most <= MOST_RELEASE);
            fs::write(to, body)?;
            Ok(())
        }
    }

    const SOURCE: &str = "https://github.com/o/r/releases";

    fn release(counter: u64) -> Vec<u8> {
        serde_json::to_vec(&Release {
            validation: None,
            counter,
            rev: "r".into(),
            created: 1,
            boxes: BTreeMap::new(),
            order: vec![],
            urgent: false,
            rollback: None,
        })
        .unwrap()
    }

    #[test]
    fn rollback_restores_exact_artifacts_with_a_new_signed_counter() {
        let k = Keys::new("rollback");
        let mut target: Release = serde_json::from_slice(&release(4)).unwrap();
        target.boxes.insert(
            "one".into(),
            System {
                system: "/nix/store/old-system".into(),
                closure: "old-hash".into(),
                bytes: 100,
                update_state_protocol: Some(UPDATE_STATE_PROTOCOL),
                release_signers: Some("a".repeat(64)),
                service_contracts: Some("c".repeat(64)),
                validation_policy: Some("v".repeat(64)),
                control_capabilities: None,
                control_architecture: None,
            },
        );
        let mut current = target.clone();
        current.counter = 8;
        current.created = 20;
        current.boxes.get_mut("one").unwrap().system = "/nix/store/new-system".into();
        let order = Release::rollback_to(&current, &target, 30).unwrap();
        assert_eq!(order.counter, 9);
        assert_eq!(order.boxes, target.boxes);
        assert_eq!(
            order.rollback,
            Some(Rollback {
                withdrawn: 8,
                target: 4
            })
        );
        assert!(order.urgent);
        let words = serde_json::to_vec(&order).unwrap();
        let sig = k.dir.join("rollback.sig");
        fs::write(&sig, k.sign("key", NAMESPACE, &words)).unwrap();
        assert_eq!(verify(&words, &sig, &k.dir.join("signers")).unwrap(), order);
        let mut changed = order.clone();
        changed.rollback.as_mut().unwrap().target = 3;
        assert!(verify(
            &serde_json::to_vec(&changed).unwrap(),
            &sig,
            &k.dir.join("signers")
        )
        .is_err());
        fs::write(&sig, k.sign("stranger", NAMESPACE, &words)).unwrap();
        assert!(verify(&words, &sig, &k.dir.join("signers")).is_err());
        fs::write(&sig, k.sign("key", INDEX_NAMESPACE, &words)).unwrap();
        assert!(verify(&words, &sig, &k.dir.join("signers")).is_err());
        for invalid in [
            Rollback {
                withdrawn: 9,
                target: 4,
            },
            Rollback {
                withdrawn: 8,
                target: 8,
            },
            Rollback {
                withdrawn: 8,
                target: 10,
            },
        ] {
            changed.rollback = Some(invalid);
            let words = serde_json::to_vec(&changed).unwrap();
            fs::write(&sig, k.sign("key", NAMESPACE, &words)).unwrap();
            assert!(verify(&words, &sig, &k.dir.join("signers")).is_err());
        }
        assert!(Release::rollback_to(&target, &current, 30).is_err());
        assert!(Release::rollback_to(&current, &target, 19).is_err());
        let mut old_trust = target.clone();
        old_trust.boxes.get_mut("one").unwrap().release_signers = Some("b".repeat(64));
        assert!(Release::rollback_to(&current, &old_trust, 30).is_err());
        old_trust.boxes.get_mut("one").unwrap().release_signers = None;
        assert!(Release::rollback_to(&current, &old_trust, 30).is_err());
        for protocol in [None, Some(0), Some(1), Some(UPDATE_STATE_PROTOCOL + 1)] {
            let mut unsupported = target.clone();
            unsupported
                .boxes
                .get_mut("one")
                .unwrap()
                .update_state_protocol = protocol;
            assert!(Release::rollback_to(&current, &unsupported, 30).is_err());
            // A hand-written but correctly signed order is refused too.
            let mut unsupported = order.clone();
            unsupported
                .boxes
                .get_mut("one")
                .unwrap()
                .update_state_protocol = protocol;
            let words = serde_json::to_vec(&unsupported).unwrap();
            fs::write(&sig, k.sign("key", NAMESPACE, &words)).unwrap();
            assert!(verify(&words, &sig, &k.dir.join("signers")).is_err());
        }
        current
            .boxes
            .insert("new-box".into(), current.boxes["one"].clone());
        assert!(Release::rollback_to(&current, &target, 30).is_err());
    }

    #[test]
    fn protocol_is_read_from_the_original_artifact_and_never_guessed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(update_state_protocol(dir.path()).unwrap(), None);
        fs::create_dir_all(dir.path().join("etc/commonty")).unwrap();
        let file = dir.path().join("etc/commonty/update-state-protocol");
        fs::write(&file, "1\n").unwrap();
        assert_eq!(update_state_protocol(dir.path()).unwrap(), Some(1));
        fs::write(&file, "unknown").unwrap();
        assert!(update_state_protocol(dir.path()).is_err());
    }

    #[test]
    fn a_release_without_waves_or_urgency_reads_as_before_them() {
        let r: Release =
            serde_json::from_str(r#"{"counter":1,"rev":"r","created":1,"boxes":{}}"#).unwrap();
        assert!(r.order.is_empty() && !r.urgent);
        let plain = serde_json::to_string(&r).unwrap();
        assert!(
            !plain.contains("order") && !plain.contains("urgent"),
            "{plain}"
        );
    }

    fn published(
        k: &Keys,
        index: &Newest,
        index_key: &str,
        namespace: &str,
        counter: u64,
    ) -> Served {
        let index_json = serde_json::to_vec(index).unwrap();
        let mut files = Served::new();
        files.insert(index_url(SOURCE), index_json.clone());
        files.insert(
            format!("{}.sig", index_url(SOURCE)),
            k.sign(index_key, namespace, &index_json),
        );
        let base = base(SOURCE, &tag(counter));
        files.insert(format!("{base}/release.json"), release(counter));
        files.insert(
            format!("{base}/release.json.sig"),
            k.sign("key", NAMESPACE, &release(counter)),
        );
        files
    }

    #[test]
    fn the_index_leads_to_its_release_and_nowhere_else() {
        let k = Keys::new("index");
        let signers = k.dir.join("signers");
        let at = |files: &Served, kept| locate(SOURCE, kept, serve(files), &k.dir, &signers);

        let files = published(&k, &Newest::os(SOURCE, 7), "key", INDEX_NAMESPACE, 7);
        let place = at(&files, Some(6)).unwrap();
        assert_eq!(
            place,
            Place {
                base: base(SOURCE, "v0.7"),
                counter: Some(7)
            }
        );
        assert_eq!(
            fetch_at(&place, serve(&files), &k.dir, &signers)
                .unwrap()
                .counter,
            7
        );
        // the same release is no rollback; the box's own plan says it is not new
        assert!(at(&files, Some(7)).is_ok());

        let older = at(&files, Some(8)).unwrap_err().to_string();
        assert!(older.contains("older than 8"), "{older}");

        let stranger = published(&k, &Newest::os(SOURCE, 7), "stranger", INDEX_NAMESPACE, 7);
        assert!(at(&stranger, None).is_err());
        // a signature made for a release is not one of an index
        let wrong_kind = published(&k, &Newest::os(SOURCE, 7), "key", NAMESPACE, 7);
        assert!(at(&wrong_kind, None).is_err());

        let elsewhere = Newest {
            base: "https://evil.example/v0.7".into(),
            ..Newest::os(SOURCE, 7)
        };
        assert!(at(&published(&k, &elsewhere, "key", INDEX_NAMESPACE, 7), None).is_err());

        // an index that names 9 where release 7 is
        let mut mixed = published(&k, &Newest::os(SOURCE, 9), "key", INDEX_NAMESPACE, 7);
        let at9 = base(SOURCE, "v0.9");
        for name in ["release.json", "release.json.sig"] {
            let moved = mixed[&format!("{}/{name}", base(SOURCE, "v0.7"))].clone();
            mixed.insert(format!("{at9}/{name}"), moved);
        }
        let place = at(&mixed, None).unwrap();
        let disagree = fetch_at(&place, serve(&mixed), &k.dir, &signers).unwrap_err();
        assert!(disagree.to_string().contains("disagree"), "{disagree}");
    }

    // The index and its signature in one file: read first, so an old
    // signature beside a new os.json (a cache between the two uploads) is
    // never what a box checks; a source with only the pair (published before
    // the envelope) still reads; an envelope whose halves disagree is refused
    #[test]
    fn the_index_envelope_is_one_fetch_and_the_pair_still_reads() {
        let k = Keys::new("envelope");
        let signers = k.dir.join("signers");
        let at = |files: &Served| locate(SOURCE, Some(6), serve(files), &k.dir, &signers);
        let index8 = serde_json::to_vec(&Newest::os(SOURCE, 8)).unwrap();
        let sig8 = k.sign("key", INDEX_NAMESPACE, &index8);

        // a cache serving release 8's os.json beside 7's signature, and the envelope
        let mut files = published(&k, &Newest::os(SOURCE, 7), "key", INDEX_NAMESPACE, 7);
        files.extend(published(&k, &Newest::os(SOURCE, 8), "key", INDEX_NAMESPACE, 8));
        let mut mismatched = files.clone();
        mismatched.insert(index_url(SOURCE), index8.clone());
        mismatched.insert(format!("{}.sig", index_url(SOURCE)), k.sign("key", INDEX_NAMESPACE, &serde_json::to_vec(&Newest::os(SOURCE, 7)).unwrap()));
        let paired = at(&mismatched).unwrap_err();
        assert!(not_signed(&paired), "{paired:#}");
        mismatched.insert(signed_index_url(SOURCE), envelope(&index8, &sig8));
        assert_eq!(at(&mismatched).unwrap().counter, Some(8), "the envelope is read first");

        // only the pair, as published before the envelope
        assert_eq!(at(&files).unwrap().counter, Some(8));

        // an envelope whose signature is over another index, or that has none
        let mut torn = files.clone();
        let sig7 = k.sign("key", INDEX_NAMESPACE, &serde_json::to_vec(&Newest::os(SOURCE, 7)).unwrap());
        torn.insert(signed_index_url(SOURCE), envelope(&index8, &sig7));
        assert!(not_signed(&at(&torn).unwrap_err()));
        torn.insert(signed_index_url(SOURCE), index8.clone());
        assert!(at(&torn).is_err());
        // one a stranger signed
        torn.insert(signed_index_url(SOURCE), envelope(&index8, &k.sign("stranger", INDEX_NAMESPACE, &index8)));
        assert!(not_signed(&at(&torn).unwrap_err()));

        // the envelope's halves are the index and signature exactly
        let e = envelope(&index8, &sig8);
        assert_eq!(open_envelope(&e), Some((&index8[..], &sig8[..])));
        assert_eq!(open_envelope(&e[..e.len() - 10]), None, "cut short");
    }

    // A signature that does not check out is asked again after each wait,
    // then given up; anything else is the answer at once
    #[test]
    fn a_signature_failure_is_asked_again_and_nothing_else_is() {
        use std::cell::{Cell, RefCell};
        let waits = [std::time::Duration::from_secs(1), std::time::Duration::from_secs(2)];
        let slept = RefCell::new(Vec::new());
        let sleep = |d| slept.borrow_mut().push(d);
        let calls = Cell::new(0);
        let got = retrying(&waits, sleep, || {
            calls.set(calls.get() + 1);
            if calls.get() < 3 { Err(anyhow::Error::new(NotSigned).context("index")) } else { Ok(7) }
        });
        assert_eq!((got.unwrap(), calls.get()), (7, 3));
        assert_eq!(*slept.borrow(), waits.to_vec());

        calls.set(0);
        let never = retrying(&waits, |_| {}, || -> Result<u8> {
            calls.set(calls.get() + 1);
            Err(NotSigned.into())
        });
        assert!(not_signed(&never.unwrap_err()));
        assert_eq!(calls.get(), 3, "once, then once after each wait");

        calls.set(0);
        let other = retrying(&waits, |_| panic!("waited"), || -> Result<u8> {
            calls.set(calls.get() + 1);
            bail!("404")
        });
        assert!(other.is_err() && calls.get() == 1);
    }

    #[test]
    fn without_an_index_the_release_marked_latest_and_flat_sources_as_before() {
        let k = Keys::new("no-index");
        let signers = k.dir.join("signers");
        let none = Served::new();
        assert_eq!(
            locate(SOURCE, Some(3), serve(&none), &k.dir, &signers).unwrap(),
            Place {
                base: latest(SOURCE),
                counter: None
            }
        );
        assert_eq!(
            locate(
                "http://192.168.1.250",
                Some(3),
                serve(&none),
                &k.dir,
                &signers
            )
            .unwrap(),
            Place {
                base: "http://192.168.1.250".into(),
                counter: None
            }
        );
    }

    /// Answer one request with `head`, then 16 KiB chunks until the reader
    /// hangs up or `chunks` are sent; how many went is sent back
    fn stream(head: &'static str, chunks: usize) -> (String, std::sync::mpsc::Receiver<usize>) {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let mut sent = 0;
            if s.write_all(head.as_bytes()).is_ok() {
                let chunk = vec![b'x'; 16 * 1024];
                while sent < chunks
                    && write!(s, "{:x}\r\n", chunk.len()).is_ok()
                    && s.write_all(&chunk).is_ok()
                    && s.write_all(b"\r\n").is_ok()
                {
                    sent += 1;
                }
                let _ = s.write_all(b"0\r\n\r\n");
            }
            let _ = tx.send(sent);
        });
        (format!("http://{addr}/os.json"), rx)
    }

    const CHUNKED: &str =
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";

    #[test]
    fn an_endless_download_is_cut_off_at_the_cap() {
        let k = Keys::new("endless");
        let to = k.dir.join("got");
        // 64 MiB offered without a length
        let (url, sent) = stream(CHUNKED, 4096);
        assert!(download(&url, &to, MOST_INDEX).is_err());
        let taken = sent.recv().unwrap();
        assert!(taken < 4096, "the whole body was sent: {taken} chunks");
        assert!(!to.exists());
        let (url, _) = stream(CHUNKED, 2);
        download(&url, &to, MOST_INDEX).unwrap();
        assert_eq!(fs::metadata(&to).unwrap().len(), 32 * 1024);
        let (url, _) = stream(
            "HTTP/1.1 200 OK\r\nContent-Length: 1000000000\r\nConnection: close\r\n\r\n",
            0,
        );
        assert!(download(&url, &to, MOST_INDEX).is_err());
    }
    // The index is replaced in place at each release. A cache still holding
    // the one before under the address boxes ask for (GitHub's asset CDN,
    // seconds after release 44 replaced 43) is passed by: each read asks at
    // an address of its own, which no cache has seen
    #[test]
    fn a_cache_holding_the_old_index_is_passed_by() {
        use std::cell::RefCell;
        let k = Keys::new("stale-cache");
        let signers = k.dir.join("signers");
        let signed = |n: u64| {
            let index = serde_json::to_vec(&Newest::os(SOURCE, n)).unwrap();
            envelope(&index, &k.sign("key", INDEX_NAMESPACE, &index))
        };
        let mut origin = published(&k, &Newest::os(SOURCE, 8), "key", INDEX_NAMESPACE, 8);
        origin.insert(signed_index_url(SOURCE), signed(8));
        // what the cache kept from before release 8, under the plain address
        let cache = RefCell::new(Served::from([(signed_index_url(SOURCE), signed(7))]));
        let asked = RefCell::new(Vec::new());
        let through_cache = |url: &str, to: &Path, most: u64| -> Result<()> {
            asked.borrow_mut().push(url.to_string());
            let kept = cache.borrow().get(url).cloned();
            let body = match kept {
                Some(body) => body,
                None => {
                    serve(&origin)(url, to, most)?;
                    let body = fs::read(to)?;
                    cache.borrow_mut().insert(url.to_string(), body.clone());
                    body
                }
            };
            fs::write(to, body)?;
            Ok(())
        };
        // the plain address is what a box read before: the old index
        through_cache(&signed_index_url(SOURCE), &k.dir.join("plain"), MOST_INDEX).unwrap();
        let plain = fs::read(k.dir.join("plain")).unwrap();
        assert_eq!(plain, signed(7));
        for _ in 0..2 {
            let place = locate(SOURCE, Some(7), through_cache, &k.dir, &signers).unwrap();
            assert_eq!(place.counter, Some(8));
        }
        let asked = asked.borrow();
        let index_reads: Vec<_> = asked[1..].iter().filter(|u| u.contains(OS_SIGNED)).collect();
        assert_eq!(index_reads.len(), 2);
        assert_ne!(index_reads[0], index_reads[1], "each read is its own address");
        assert!(index_reads.iter().all(|u| u.starts_with(&format!("{}?", signed_index_url(SOURCE)))));
    }

    // Every download tells the caches between that it wants the file as it
    // is now
    #[test]
    fn a_download_asks_past_caches() {
        use std::io::Read;
        let k = Keys::new("no-cache");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            while !request.ends_with(b"\r\n\r\n") {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            tx.send(String::from_utf8(request).unwrap()).unwrap();
        });
        let url = fresh(&format!("http://{addr}/download/index/os.signed"));
        download(&url, &k.dir.join("got"), MOST_INDEX).unwrap();
        let request = rx.recv().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /download/index/os.signed?fresh="), "{request}");
        assert!(request.contains("\r\ncache-control: no-cache\r\n"), "{request}");
        assert!(request.contains("\r\npragma: no-cache\r\n"), "{request}");
    }
}

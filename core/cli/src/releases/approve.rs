//! Making a release: builders say what they built; the admin's own machine
//! checks that they agree, shows what changed, and signs.
use crate::install::check_name;
use anyhow::{bail, Context, Result};
use commonty::release::{self, Release, System};
use commonty::FLEET;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// What one builder built from one commit
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Build {
    pub rev: String,
    pub boxes: BTreeMap<String, System>,
}

#[derive(clap::Args)]
pub struct Manifest {
    /// The commit these systems were built from
    #[arg(long)]
    pub rev: String,
    /// <box>=<system store path>, built here
    #[arg(required = true)]
    pub systems: Vec<String>,
}

#[derive(clap::Args)]
pub struct Approve {
    /// What a builder built (`commonty manifest`). Two that agree are needed
    #[arg(long = "build", required = true)]
    pub builds: Vec<PathBuf>,
    /// Take one builder's word. Only while the fleet has not got two
    #[arg(long)]
    pub one_builder: bool,
    /// The release in force, if any: the new one counts on from it
    #[arg(long)]
    pub previous: Option<PathBuf>,
    /// Where to write release.json and its signature
    #[arg(long)]
    pub out: PathBuf,
    /// The signing key: a key file, or the public half of one an agent holds
    #[arg(long)]
    pub key: PathBuf,
    /// The checkout of the fleet's repository, to show what changed
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
    /// Do not ask before signing (tests)
    #[arg(long)]
    pub yes: bool,
    /// For an urgent fix: every box takes it at once, without waiting for
    /// the boxes before it
    #[arg(long)]
    pub urgent: bool,
}

/// A builder's words are shown to the admin, handed to git and run on boxes:
/// nothing is taken that is not exactly the shape it says it is
fn check_shape<'a>(
    rev: &str,
    boxes: impl IntoIterator<Item = (&'a String, &'a System)>,
) -> Result<()> {
    if !matches!(rev.len(), 40 | 64) || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("{rev:?} is not a full commit id");
    }
    for (name, system) in boxes {
        check_name(name)?;
        let store_name = system.system.strip_prefix("/nix/store/").unwrap_or("");
        let plain = |c: char| c.is_ascii_alphanumeric() || "+-._?=".contains(c);
        if store_name.len() < 34 || !store_name.chars().all(plain) {
            bail!("{:?} is not a system in the nix store", system.system);
        }
        if system.closure.len() != 64 || !system.closure.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("{name}: that is not a digest of a closure");
        }
    }
    Ok(())
}

pub fn manifest(args: &Manifest) -> Result<()> {
    let mut boxes = BTreeMap::new();
    for pair in &args.systems {
        let (name, path) = pair.split_once('=').context("say <box>=<system>")?;
        boxes.insert(name.to_string(), release::closure(path)?);
    }
    check_shape(&args.rev, &boxes)?;
    let build = Build {
        rev: args.rev.clone(),
        boxes,
    };
    println!("{}", serde_json::to_string_pretty(&build)?);
    Ok(())
}

/// The one thing every builder says, or why there is no one thing
fn agreed(builds: &[Build], one_builder: bool) -> Result<&Build> {
    let first = builds.first().context("no build")?;
    if builds.len() < 2 && !one_builder {
        bail!("two builders must agree; there is one build");
    }
    for other in &builds[1..] {
        if other.rev != first.rev {
            bail!("the builds are of different commits");
        }
        let names: std::collections::BTreeSet<_> =
            first.boxes.keys().chain(other.boxes.keys()).collect();
        for name in names {
            if first.boxes.get(name) != other.boxes.get(name) {
                bail!("the builders disagree about {name}: nothing is signed");
            }
        }
    }
    Ok(first)
}

pub fn approve(args: &Approve) -> Result<()> {
    let builds: Vec<Build> = args.builds.iter().map(|p| read(p)).collect::<Result<_>>()?;
    // the same file named twice is one builder's word
    if !args.one_builder && args.builds.len() > 1 {
        let distinct: std::collections::BTreeSet<_> = args
            .builds
            .iter()
            .map(fs::canonicalize)
            .collect::<std::io::Result<_>>()?;
        if distinct.len() < 2 {
            bail!("two builders must agree; the same file was named twice");
        }
    }
    for build in &builds {
        check_shape(&build.rev, &build.boxes)?;
    }
    let build = agreed(&builds, args.one_builder)?;
    let previous: Option<Release> = args.previous.as_deref().map(read).transpose()?;
    if let Some(p) = &previous {
        check_shape(&p.rev, &p.boxes)?;
    }
    let release = Release {
        counter: previous.as_ref().map_or(0, |p| p.counter + 1),
        rev: build.rev.clone(),
        created: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        boxes: build.boxes.clone(),
        order: order(&args.repo, build.boxes.keys()),
        urgent: args.urgent,
        rollback: None,
    };

    println!("release {} of commit {}", release.version(), release.rev);
    if args.one_builder && builds.len() < 2 {
        println!("WARNING: one builder alone. Nothing has checked it.");
    } else {
        println!("{} builders agree.", builds.len());
    }
    show_changes(&args.repo, previous.as_ref(), &release);
    for (name, system) in &release.boxes {
        println!("  {name}: {}", system.system);
    }
    if release.urgent {
        println!("URGENT: every box takes it at once.");
    } else {
        println!("in this order: {}", release.order.join(", "));
    }
    if !args.yes {
        print!("Type the release's version to sign it: ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        if line.trim() != release.version() {
            bail!("nothing is signed");
        }
    }
    sign(&args.out, &args.key, &release)
}

/// The boxes, least important first: by the `importance` in each box's facts
/// (fleet/boxes/<name>.json; 0 where it says none), then by name
pub fn order<'a>(repo: &Path, names: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let importance = |name: &str| -> i64 {
        fs::read(repo.join(FLEET).join("boxes").join(format!("{name}.json")))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|facts| facts["importance"].as_i64())
            .unwrap_or(0)
    };
    let mut out: Vec<(i64, String)> = names
        .into_iter()
        .map(|n| (importance(n), n.clone()))
        .collect();
    out.sort();
    out.into_iter().map(|(_, n)| n).collect()
}

fn show_changes(repo: &Path, previous: Option<&Release>, release: &Release) {
    let range = match previous {
        Some(p) => format!("{}..{}", p.rev, release.rev),
        None => release.rev.clone(),
    };
    let shown = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["--no-pager", "log", "--stat", "--no-decorate"])
        .args(["--end-of-options", &range, "--"])
        .status();
    if !shown.is_ok_and(|s| s.success()) {
        println!("WARNING: the changes since the last release cannot be shown from here.");
    }
}

/// Write release.json and release.json.sig, the signature first into place so
/// that a half-written pair never verifies as the new one
pub(super) fn sign(out: &Path, key: &Path, release: &Release) -> Result<()> {
    fs::create_dir_all(out)?;
    let draft = out.join("release.json.new");
    fs::write(&draft, serde_json::to_string_pretty(release)? + "\n")?;
    let signature = out.join("release.json.new.sig");
    if signature.exists() {
        bail!("{} is left from before; move it away", signature.display());
    }
    let signed = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-n", release::NAMESPACE, "-f"])
        .arg(key)
        .arg(&draft)
        .status()
        .context("running ssh-keygen")?;
    if !signed.success() {
        bail!("signing failed");
    }
    fs::rename(&signature, out.join("release.json.sig"))?;
    fs::rename(&draft, out.join("release.json"))?;
    println!("signed: {}", out.join("release.json").display());
    Ok(())
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_slice(&text).with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(rev: &str, system: &str) -> Build {
        let mut boxes = BTreeMap::new();
        boxes.insert(
            "one".into(),
            System {
                system: system.into(),
                closure: "c".into(),
                bytes: 1,
                update_state_protocol: None,
                release_signers: None,
                service_contracts: None,
                control_capabilities: None,
                control_architecture: None,
            },
        );
        Build {
            rev: rev.into(),
            boxes,
        }
    }

    #[test]
    fn only_what_has_the_right_shape_is_taken() {
        let rev = "a".repeat(40);
        let good = build(
            &rev,
            "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-nixos-system-one-26.05",
        );
        let mut good = good;
        good.boxes.get_mut("one").unwrap().closure = "0".repeat(64);
        assert!(check_shape(&good.rev, &good.boxes).is_ok());
        for bad in ["--output=/tmp/x", "main", "HEAD~1", &"g".repeat(40)] {
            assert!(check_shape(bad, &good.boxes).is_err(), "{bad}");
        }
        for bad in [
            "--help",
            "/nix/store/short",
            "/tmp/a-system-somewhere-else-entirely-x",
        ] {
            let mut wrong = good.boxes.clone();
            wrong.get_mut("one").unwrap().system = bad.into();
            assert!(check_shape(&rev, &wrong).is_err(), "{bad}");
        }
        let mut named = good.boxes.clone();
        let system = named.remove("one").unwrap();
        named.insert("one\u{1b}[2J".into(), system);
        assert!(check_shape(&rev, &named).is_err());
    }

    #[test]
    fn the_least_important_box_goes_first() {
        let repo = std::env::temp_dir().join(format!("commonty-order-{}", std::process::id()));
        fs::create_dir_all(repo.join(FLEET).join("boxes")).unwrap();
        fs::write(
            repo.join(FLEET).join("boxes/main.json"),
            r#"{"importance": 10}"#,
        )
        .unwrap();
        fs::write(
            repo.join(FLEET).join("boxes/spare.json"),
            r#"{"importance": -1}"#,
        )
        .unwrap();
        fs::write(repo.join(FLEET).join("boxes/b.json"), "{}").unwrap();
        let names: Vec<String> = ["main", "b", "a", "spare"].map(String::from).to_vec();
        // a box with no facts here counts as 0, as does one that says nothing
        assert_eq!(order(&repo, &names), ["spare", "a", "b", "main"]);
        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn two_that_agree_or_nothing() {
        assert!(agreed(&[build("a", "s"), build("a", "s")], false).is_ok());
        assert!(agreed(&[build("a", "s")], false).is_err());
        assert!(agreed(&[build("a", "s")], true).is_ok());
        assert!(agreed(&[build("a", "s"), build("a", "t")], false).is_err());
        assert!(agreed(&[build("a", "s"), build("b", "s")], false).is_err());
        // saying one builder does not excuse two who disagree
        assert!(agreed(&[build("a", "s"), build("a", "t")], true).is_err());
    }
}

//! Making a release: builders say what they built; the admin's own machine
//! checks that they agree, shows what changed, and signs.
use anyhow::{bail, Context, Result};
use commonty::release::{self, Release, System};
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
}

pub fn manifest(args: &Manifest) -> Result<()> {
    let mut boxes = BTreeMap::new();
    for pair in &args.systems {
        let (name, path) = pair.split_once('=').context("say <box>=<system>")?;
        boxes.insert(name.to_string(), release::closure(path)?);
    }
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
    let build = agreed(&builds, args.one_builder)?;
    let previous: Option<Release> = args.previous.as_deref().map(read).transpose()?;
    let release = Release {
        counter: previous.as_ref().map_or(1, |p| p.counter + 1),
        rev: build.rev.clone(),
        created: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        boxes: build.boxes.clone(),
    };

    println!("release {} of commit {}", release.counter, release.rev);
    if args.one_builder && builds.len() < 2 {
        println!("WARNING: one builder alone. Nothing has checked it.");
    } else {
        println!("{} builders agree.", builds.len());
    }
    show_changes(&args.repo, previous.as_ref(), &release);
    for (name, system) in &release.boxes {
        println!("  {name}: {}", system.system);
    }
    if !args.yes {
        print!("Type the release number to sign it: ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        if line.trim() != release.counter.to_string() {
            bail!("nothing is signed");
        }
    }
    sign(&args.out, &args.key, &release)
}

fn show_changes(repo: &Path, previous: Option<&Release>, release: &Release) {
    let range = match previous {
        Some(p) => format!("{}..{}", p.rev, release.rev),
        None => release.rev.clone(),
    };
    let shown = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["--no-pager", "log", "--stat", "--no-decorate", &range, "--"])
        .status();
    if !shown.is_ok_and(|s| s.success()) {
        println!("WARNING: the changes since the last release cannot be shown from here.");
    }
}

/// Write release.json and release.json.sig, the signature first into place so
/// that a half-written pair never verifies as the new one
fn sign(out: &Path, key: &Path, release: &Release) -> Result<()> {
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
            },
        );
        Build {
            rev: rev.into(),
            boxes,
        }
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

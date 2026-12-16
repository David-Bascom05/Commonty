//! `commonty map`: the fleet's public files (docs/design/storage.md, Public
//! fleet files: Delivery) put in the GitHub release tagged `map`, which every
//! box reads. The storage command makes them: Protomaps' planet read once
//! and checked against Protomaps' build list, the glyph pack the flake
//! builds, each with its record, and the index naming them, all signed with
//! the admin key. Run with each release: a newer planet replaces the
//! published one only every `--every` days, and nothing changed is signed again.
use super::github::Client;
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(clap::Args)]
pub struct Map {
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// The admin key: a key file, or the public half of one an agent holds
    #[arg(long)]
    key: PathBuf,
    /// Where to put the files. A new place if unset
    #[arg(long)]
    out: Option<PathBuf>,
    /// Stop once the files are made
    #[arg(long)]
    no_upload: bool,
    /// This Protomaps build (YYYYMMDD) instead of the newest
    #[arg(long)]
    build: Option<u64>,
    /// Days a published planet is kept before a newer build replaces it
    #[arg(long, default_value_t = 28)]
    every: u64,
}

const TAG: &str = "map";
// the index last, so a box never reads an index naming records not up yet
const FILES: [&str; 4] = ["glyphs.pack", "glyphs.pack.record", "planet.pmtiles.record", "map.signed"];

fn built(repo: &Path, attr: &str) -> Result<PathBuf> {
    let out = Command::new("nix")
        .args(["--extra-experimental-features", "nix-command flakes", "build", "--no-link", "--print-out-paths"])
        .arg(format!("path:{}#{attr}", repo.display()))
        .stderr(Stdio::inherit())
        .output()
        .context("running nix")?;
    if !out.status.success() {
        bail!("building {attr} failed");
    }
    Ok(PathBuf::from(String::from_utf8(out.stdout)?.trim()))
}

pub fn run(args: &Map) -> Result<()> {
    let repo = args.repo.canonicalize().context("the repository")?;
    let fleet = repo.join(FLEET).join("fleet.json");
    let out = match &args.out {
        Some(o) => o.clone(),
        None => std::env::temp_dir().join(format!("commonty-map-{}", std::process::id())),
    };
    println!("building the glyphs and the storage command");
    let glyphs = built(&repo, "map-glyphs")?;
    let storage = built(&repo, "storage")?.join("bin").join("commonty-storage");
    let mut make = Command::new(&storage);
    make.args(["public", "release", "--fleet"]).arg(&fleet).arg("--key").arg(&args.key)
        .arg("--glyphs").arg(&glyphs).arg("--out").arg(&out).args(["--every", &args.every.to_string()]);
    if let Some(b) = args.build {
        make.args(["--build", &b.to_string()]);
    }
    if !make.status().context("running commonty-storage")?.success() {
        bail!("the public files were not made");
    }
    if args.no_upload {
        println!("made in {}", out.display());
        return Ok(());
    }
    let sources: serde_json::Value = serde_json::from_slice(&std::fs::read(&fleet)?)?;
    let source = sources["releaseSources"][0].as_str().context("fleet.json names no releaseSources")?;
    let gh = super::publish::github(source).context("the release source is not a GitHub repository's releases")?;
    let files: Vec<PathBuf> = FILES.iter().map(|f| out.join(f)).collect();
    Client::from_env()?.replace_titled(gh, TAG, "The map", "The fleet's public files: the map's signed records, its glyphs and the index the boxes read (docs/design/storage.md, Public fleet files). Not a release.", &files)?;
    println!("put in the release tagged {TAG}; the boxes fetch what is new within six hours");
    Ok(())
}

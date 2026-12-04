//! Who can open each box's secrets file: that box, and the admin's editing
//! keys (the one behind the laptop's TPM PIN, and the offline spare). Nobody
//! else, and no box another's.
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(clap::Subcommand)]
pub enum Secrets {
    /// Write .sops.yaml from the fleet's editors and each box's key
    Rules(Repo),
    /// Fail if any secrets file can be opened by someone else, or not by all
    /// who should
    Check(Repo),
}

#[derive(clap::Args)]
pub struct Repo {
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    secrets_editors: Vec<String>,
}

pub fn run(command: &Secrets) -> Result<()> {
    match command {
        Secrets::Rules(args) => {
            let path = args.repo.join(".sops.yaml");
            fs::write(&path, rules(&boxes(&args.repo)?, &editors(&args.repo)?))?;
            println!("wrote {}", path.display());
            Ok(())
        }
        Secrets::Check(args) => check(&args.repo),
    }
}

fn editors(repo: &Path) -> Result<Vec<String>> {
    let text =
        fs::read_to_string(repo.join(FLEET).join("fleet.json")).context("reading fleet.json")?;
    let fleet: Fleet = serde_json::from_str(&text).context("fleet.json")?;
    if fleet.secrets_editors.len() < 2 {
        bail!("fleet.json needs two secretsEditors: the admin's key and the spare");
    }
    Ok(fleet.secrets_editors)
}

/// (name, recipient) of every box that has given its key
fn boxes(repo: &Path) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    let dir = repo.join(FLEET).join("boxes");
    if !dir.exists() {
        return Ok(out);
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "recipient") {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("a box's file name")?;
            out.push((name.into(), fs::read_to_string(&path)?.trim().into()));
        }
    }
    out.sort();
    Ok(out)
}

/// Set `key` in the box's secrets file to `value`, keeping what else is there.
/// The value never touches a disk unencrypted, nor a command line
pub fn put(repo: &Path, name: &str, key: &str, value: &str, opener: Option<&Path>) -> Result<()> {
    let rules = repo.join(".sops.yaml");
    fs::write(&rules, self::rules(&boxes(repo)?, &editors(repo)?))?;
    if !boxes(repo)?.iter().any(|(b, _)| b == name) {
        bail!("{name} has given no key for its secrets yet");
    }
    let file = format!("{FLEET}/secrets/{name}.yaml");
    let path = repo.join(&file);
    let mut all: serde_json::Map<String, serde_json::Value> = if path.exists() {
        let mut open = Command::new("sops");
        open.current_dir(repo)
            .args(["decrypt", "--output-type", "json", &file]);
        match opener {
            Some(key) => open.env("SOPS_AGE_KEY_FILE", std::path::absolute(key)?),
            None => bail!("{file} exists: name a key that opens it with --secrets-key"),
        };
        let out = open
            .stderr(Stdio::inherit())
            .output()
            .context("running sops")?;
        if !out.status.success() {
            bail!("that key does not open {file}");
        }
        serde_json::from_slice(&out.stdout)?
    } else {
        Default::default()
    };
    all.insert(key.into(), value.into());
    fs::create_dir_all(repo.join(FLEET).join("secrets"))?;
    let mut seal = Command::new("sops")
        .current_dir(repo)
        .args([
            "encrypt",
            "--filename-override",
            &file,
            "--input-type",
            "json",
        ])
        .args(["--output-type", "yaml", "/dev/stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("running sops")?;
    seal.stdin
        .take()
        .context("no stdin")?
        .write_all(serde_json::Value::Object(all).to_string().as_bytes())?;
    let out = seal.wait_with_output()?;
    if !out.status.success() || out.stdout.is_empty() {
        bail!("sops could not encrypt {file}");
    }
    fs::write(&path, out.stdout)?;
    check(repo)
}

fn rules(boxes: &[(String, String)], editors: &[String]) -> String {
    let mut out = String::from("# written by `commonty secrets rules`\ncreation_rules:\n");
    for (name, recipient) in boxes {
        let all: Vec<&str> = std::iter::once(recipient)
            .chain(editors)
            .map(String::as_str)
            .collect();
        out.push_str(&format!(
            "  - path_regex: {FLEET}/secrets/{name}\\.yaml$\n    age: {}\n",
            all.join(",")
        ));
    }
    out
}

/// The recipients a sops file was encrypted to, as its own metadata lists them
fn recipients(file: &str) -> BTreeSet<String> {
    file.lines()
        .filter_map(|line| {
            let line = line.trim_start().trim_start_matches("- ");
            line.strip_prefix("recipient: ")
                .or_else(|| line.strip_prefix("recipient = "))
        })
        .map(|r| r.trim().trim_matches('"').to_string())
        .collect()
}

fn check(repo: &Path) -> Result<()> {
    let dir = repo.join(FLEET).join("secrets");
    if !dir.exists() {
        return Ok(());
    }
    let boxes = boxes(repo)?;
    let editors = editors(repo)?;
    let mut wrong = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .context("a secrets file's name")?;
        let Some((_, own)) = boxes.iter().find(|(b, _)| b == name) else {
            wrong.push(format!("{}: no box of that name has a key", path.display()));
            continue;
        };
        let wanted: BTreeSet<String> = std::iter::once(own).chain(&editors).cloned().collect();
        let found = recipients(&fs::read_to_string(&path)?);
        if found != wanted {
            wrong.push(format!(
                "{}: encrypted to {found:?}, should be {wanted:?}",
                path.display()
            ));
        }
    }
    if !wrong.is_empty() {
        bail!("{}", wrong.join("\n"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_for_its_box_and_the_editors() {
        let file = "a: ENC[x]\nsops:\n    age:\n        - recipient: age1box\n          enc: |\n        - recipient: age1admin\n";
        let found = recipients(file);
        assert_eq!(found.len(), 2);
        assert!(found.contains("age1box") && found.contains("age1admin"));
    }

    #[test]
    fn rules_name_each_box_with_the_editors() {
        let out = rules(
            &[("one".into(), "age1one".into())],
            &["age1a".into(), "age1b".into()],
        );
        assert!(out.contains("fleet/secrets/one\\.yaml$"));
        assert!(out.contains("age: age1one,age1a,age1b"));
    }
}

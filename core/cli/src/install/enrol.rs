use crate::install::check_name;
use crate::install::ssh::Target;
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(clap::Args)]
pub struct Enrol {
    /// The box's name
    pub name: String,
    #[command(flatten)]
    pub target: Target,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
}

#[derive(clap::Args)]
pub struct Recover {
    /// fleet/recovery/<box>.age, or the copy on the box's boot partition
    pub file: PathBuf,
    /// The recovery key, typed in from paper into a file
    #[arg(short = 'i', long)]
    pub identity: PathBuf,
}

/// The key it signs to the unlock service with, and the one its secrets are
/// encrypted to
const KEY: &str = "set -e
sudo systemctl start commonty-enrol.service
cat /var/lib/commonty/box-key.spki
echo
cat /var/lib/commonty/secrets-key.pub
";

/// Ask the box to enrol until it has, then give back its recovery copy, which
/// enrolling changes
const FINISH: &str = "set -e
for i in $(seq 1 120); do
  sudo systemctl start commonty-enrol.service || true
  if sudo test -e /boot/commonty/unlock/enrolled; then
    sudo base64 -w0 /boot/commonty/unlock/recovery.age
    exit 0
  fi
  sleep 5
done
exit 1
";

/// The data pools that were not there when the box enrolled
const LEFT: &str = "for f in $(sudo ls /boot/commonty/unlock); do
  case $f in left-*) echo ${f#left-} ;; esac
done
";

pub fn run(args: &Enrol) -> Result<()> {
    run_then(args, || Ok(()))
}

/// `publish` runs once the box's key is written, to give it to the service
pub fn run_then(args: &Enrol, publish: impl FnOnce() -> Result<()>) -> Result<()> {
    check_name(&args.name)?;
    args.target.pin()?;
    let answer = args
        .target
        .script(KEY)
        .context("the box has no keys yet: has it booted with Secure Boot on?")?;
    let mut lines = answer.lines().filter(|l| !l.is_empty());
    let key = lines.next().context("no key for the unlock service")?;
    let recipient = lines
        .next()
        .filter(|l| l.starts_with("age1"))
        .context("no key for secrets")?;
    let boxes = args.repo.join(FLEET).join("boxes");
    write(&boxes.join(format!("{}.key", args.name)), key.as_bytes())?;
    write(
        &boxes.join(format!("{}.recipient", args.name)),
        recipient.as_bytes(),
    )?;
    println!(
        "give the unlock service this key for {}:\n{key}\nwaiting for the box to enrol",
        args.name
    );
    publish()?;
    let copy = args
        .target
        .script(FINISH)
        .context("the box did not enrol in time; run this again")?;
    write_recovery(&args.repo, &args.name, &copy)?;
    println!("{} is enrolled", args.name);
    let left = args.target.script(LEFT)?;
    for pool in left.split_whitespace() {
        println!(
            "{pool} was not there: it is not under the box's key yet. The box moves it \
             once it sees the disk; until then it opens with \
             /boot/commonty/unlock/recovery-{pool}.age and the recovery key"
        );
    }
    Ok(())
}

pub fn recover(args: &Recover) -> Result<()> {
    let opened = Command::new("age")
        .arg("-d")
        .arg("-i")
        .arg(&args.identity)
        .arg(&args.file)
        .stderr(Stdio::inherit())
        .output()
        .context("running age")?;
    if !opened.status.success() {
        bail!("that recovery key does not open that file");
    }
    let key = String::from_utf8(opened.stdout)?;
    println!("{}", grouped(key.trim())?);
    Ok(())
}

/// The key in groups of four, to be read off one screen and typed at another
fn grouped(key: &str) -> Result<String> {
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("that file does not hold a disk key");
    }
    let groups: Vec<&str> = (0..64).step_by(4).map(|i| &key[i..i + 4]).collect();
    Ok(groups.join("-"))
}

/// `copy` is the age file, base64
pub fn write_recovery(repo: &Path, name: &str, copy: &str) -> Result<()> {
    let mut decode = Command::new("base64")
        .arg("-d")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running base64")?;
    decode
        .stdin
        .take()
        .context("no stdin")?
        .write_all(copy.trim().as_bytes())?;
    let out = decode.wait_with_output()?;
    if !out.status.success() || !out.stdout.starts_with(b"age-encryption.org/") {
        bail!("the box's recovery copy is not an age file");
    }
    write(
        &repo
            .join(FLEET)
            .join("recovery")
            .join(format!("{name}.age")),
        &out.stdout,
    )
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(path.parent().context("no parent")?)?;
    fs::write(path, bytes)?;
    println!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_typed_in_groups() {
        let key = "0f".repeat(32);
        let out = grouped(&key).unwrap();
        assert_eq!(out.len(), 64 + 15);
        assert_eq!(out.replace('-', ""), key);
        assert!(grouped("abc").is_err());
        assert!(grouped(&"g".repeat(64)).is_err());
    }
}

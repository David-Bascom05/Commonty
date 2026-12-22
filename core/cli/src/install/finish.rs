//! After the install: wait for the box to come up with Secure Boot on, enrol it,
//! restart it to see that it opens by itself, and commit its files. Safe to run
//! again
use crate::fleet::alerts;
use crate::fleet::unlock::{self, Signed};
use crate::install::enrol::{self, Enrol};
use crate::install::lan;
use crate::install::ssh::Target;
use crate::install::{check_name, Scratch};
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(clap::Args)]
pub struct Finish {
    /// The box's name
    pub name: String,
    /// The admin's key: to log in with, and to sign to the unlock service
    #[arg(short = 'i', long)]
    pub identity: String,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
    /// The unlock service. fleet.json's unlockUrl if unset
    #[arg(long)]
    pub url: Option<String>,
}

/// A first boot makes keys and restarts; a slow machine takes a while
const PATIENCE: Duration = Duration::from_secs(15 * 60);

// each test on its own line: `set -e` passes over a failed test that is not
// the last of an `&&` list, and a box still in setup mode (its first boot,
// before it enrols its Secure Boot keys and restarts) answered as ready
const READY: &str = "set -e
v() { od -An -tu1 -j4 -N1 /sys/firmware/efi/efivars/$1-8be4df61-93ca-11d2-aa0d-00e098032b8c | tr -d ' '; }
[ \"$(v SecureBoot)\" = 1 ]
[ \"$(v SetupMode)\" = 0 ]
cat /proc/sys/kernel/random/boot_id
";

/// The box, found by its host key and answering `READY` with a boot other than
/// `not`
fn wait(key: &str, args: &Finish, work: &Path, not: &str) -> Result<(Target, String)> {
    let began = Instant::now();
    let mut last: Option<String> = None;
    while began.elapsed() < PATIENCE {
        if let Some((address, fingerprint)) = lan::with_key(key, last.as_deref())? {
            let target = Target {
                host: format!("admin@{address}"),
                identity: Some(args.identity.clone()),
                fingerprint,
                known_hosts: work.join("box").display().to_string(),
            };
            last = Some(address);
            if target.pin().is_ok() {
                if let Ok(boot) = target.script(READY) {
                    if boot.trim() != not {
                        return Ok((target, boot.trim().to_string()));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    match last {
        Some(address) => bail!("the box at {address} did not come up with Secure Boot on. Check its firmware, then run `commonty finish {}`", args.name),
        None => bail!("the box was not seen again. Is it starting from its disk, with the cable in? Then run `commonty finish {}`", args.name),
    }
}

pub fn run(args: &Finish) -> Result<()> {
    check_name(&args.name)?;
    let path = args
        .repo
        .join(FLEET)
        .join("boxes")
        .join(format!("{}.hostkey", args.name));
    let key = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let key = lan::key_of(&key).context("that is not a host key")?;
    let work = Scratch::new()?;

    println!("waiting for {} to start for the first time", args.name);
    let (target, boot) = wait(&key, args, &work.0, "")?;
    let signed = Signed {
        key: PathBuf::from(&args.identity),
        repo: args.repo.clone(),
        url: args.url.clone(),
    };
    enrol::run_then(
        &Enrol {
            name: args.name.clone(),
            target: target.clone(),
            repo: args.repo.clone(),
        },
        || {
            unlock::publish(&signed)?;
            alerts::publish(&signed).map(|_| ())
        },
    )?;

    println!("restarting it, to see that it opens by itself");
    target.script("sudo systemd-run --quiet --on-active=3 systemctl reboot\n")?;
    let (target, _) = wait(&key, args, &work.0, &boot)?;
    target
        .script("sudo journalctl -b -o cat | grep -qF 'unlock: unlocked (both halves)'\n")
        .context("it came up, but not from both halves")?;
    println!("{} restarted and opened by itself", args.name);
    commit(&args.repo, &args.name)
}

/// The box's files, committed; pushing is the admin's to do
fn commit(repo: &Path, name: &str) -> Result<()> {
    let files: Vec<String> = ["json", "key", "recipient", "hostkey"]
        .iter()
        .map(|kind| format!("{FLEET}/boxes/{name}.{kind}"))
        .chain([format!("{FLEET}/recovery/{name}.age")])
        .filter(|f| repo.join(f).exists())
        .collect();
    let git = |words: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(words)
            .args(&files)
            .status()
            .is_ok_and(|s| s.success())
    };
    if git(&["add", "--"]) && git(&["commit", "-q", "-m", &format!("Box: {name}"), "--"]) {
        println!("committed its files; push when you are ready");
    } else {
        println!("could not commit; its files are: {}", files.join(" "));
    }
    Ok(())
}

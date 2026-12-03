use crate::machine::{self, Machine};
use crate::ssh::Target;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(clap::Args)]
pub struct Install {
    /// The box's name, which is also its host name
    pub name: String,
    #[command(flatten)]
    pub target: Target,
    /// A disk for the system pool, as `probe` names it. Repeat for matching disks
    #[arg(long = "system-disk", required = true)]
    pub system: Vec<String>,
    /// A disk for a separate data pool
    #[arg(long = "data-disk")]
    pub data: Vec<String>,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
    /// Do not ask before erasing
    #[arg(long)]
    pub yes: bool,
    /// A test machine: allow it to be under the minimum sizes
    #[arg(long)]
    pub test_machine: bool,
    /// Install these instead of building: the partitioning script and the system
    #[arg(long, num_args = 2, value_names = ["DISKO", "SYSTEM"])]
    pub store_paths: Option<Vec<String>>,
}

/// boxes/<name>.json, which nix/box.nix reads
#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub system: String,
    pub host_id: String,
    pub disks: Disks,
    pub initrd_modules: Vec<String>,
    /// which of the TPM's boot measurements the disk key is tied to
    #[serde(default = "sha256")]
    pub pcr_bank: String,
}

fn sha256() -> String {
    "sha256".into()
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Disks {
    pub system: Vec<String>,
    pub data: Vec<String>,
}

pub fn run(args: &Install) -> Result<()> {
    check_name(&args.name)?;
    let machine = machine::probe(&args.target)?;
    let mut problems = machine.problems(args.test_machine);
    problems.extend(machine.disk_problems(&args.system, &args.data, args.test_machine));
    if !problems.is_empty() {
        bail!("nothing was erased:\n  {}", problems.join("\n  "));
    }
    if machine.pcr_bank() == Some("sha1") {
        println!("note: {}", machine::OLD_BANK);
    }
    confirm(args, &machine)?;

    let facts = write_facts(args, &machine)?;
    let (disko, system) = match &args.store_paths {
        Some(paths) => (paths[0].clone(), paths[1].clone()),
        None => build(&args.repo, &args.name)?,
    };

    let work = Scratch::new()?;
    let mut command = Command::new("nixos-anywhere");
    command.args([
        "--phases",
        "disko,install",
        "--store-paths",
        &disko,
        &system,
    ]);
    for option in args.target.options() {
        command.args(["--ssh-option", &option]);
    }
    if let Some(identity) = &args.target.identity {
        command.args(["-i", identity]);
    }
    for pool in pools(&facts) {
        let key = work.random_key(pool)?;
        command
            .arg("--disk-encryption-keys")
            .arg(format!("/run/commonty/{pool}.key"))
            .arg(key);
    }
    command.arg(&args.target.host);
    // nothing to type from here on, and with a terminal on its input it would
    // take that terminal over
    command.stdin(std::process::Stdio::null());
    let status = command.status().context("running nixos-anywhere")?;
    if !status.success() {
        bail!("the install failed ({status}); it is safe to run again");
    }
    // the pools leave the installer's throwaway keys for the box's own
    args.target
        .script("set -e\nnixos-enter --root /mnt -c commonty-install-key >&2\n")?;
    keep_recovery_copy(args)?;
    // an exported pool imports at the next boot without being forced
    args.target
        .script("set -e\nsync\numount -R /mnt\nzpool export -a\n")?;
    println!("{} is installed", args.name);
    Ok(())
}

/// The box's disk key, encrypted to the recovery key, kept in the repository
/// too: a damaged boot partition then loses nothing
fn keep_recovery_copy(args: &Install) -> Result<()> {
    let copy = args.target.script(
        "set -e\nf=/mnt/boot/commonty/unlock/recovery.age\nif [ -e $f ]; then base64 -w0 $f; fi\n",
    )?;
    if !copy.is_empty() {
        crate::enrol::write_recovery(&args.repo, &args.name, &copy)?;
    }
    Ok(())
}

pub fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        bail!("a box's name is up to 32 of a-z, 0-9 and -, starting with a letter");
    }
    Ok(())
}

fn confirm(args: &Install, machine: &Machine) -> Result<()> {
    println!(
        "Everything on these disks of {} will be erased:",
        args.target.address()
    );
    for id in args.system.iter().chain(&args.data) {
        let disk = machine
            .disks
            .iter()
            .find(|d| &d.id == id)
            .context("disk gone")?;
        println!("  {id}  {} GB  {}", disk.bytes / 1_000_000_000, disk.model);
    }
    if args.yes {
        return Ok(());
    }
    print!("Type the box's name to go on: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    if line.trim() != args.name {
        bail!("nothing was erased");
    }
    Ok(())
}

fn write_facts(args: &Install, machine: &Machine) -> Result<Facts> {
    let path = args.repo.join("boxes").join(format!("{}.json", args.name));
    // a box installed again keeps its id
    let host_id = match fs::read_to_string(&path) {
        Ok(old) => serde_json::from_str::<Facts>(&old)?.host_id,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => hex(&random::<4>()?),
        Err(e) => return Err(e.into()),
    };
    let facts = Facts {
        system: format!("{}-linux", machine.arch),
        host_id,
        disks: Disks {
            system: args.system.clone(),
            data: args.data.clone(),
        },
        initrd_modules: machine.modules.iter().cloned().collect(),
        pcr_bank: machine.pcr_bank().context("no boot measurements")?.into(),
    };
    fs::create_dir_all(path.parent().context("no parent")?)?;
    fs::write(&path, serde_json::to_string_pretty(&facts)? + "\n")?;
    println!("wrote {}", path.display());
    Ok(facts)
}

/// Build what to install. The flake sees only files git knows.
fn build(repo: &Path, name: &str) -> Result<(String, String)> {
    let added = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["add", "--intent-to-add", &format!("boxes/{name}.json")])
        .status()?;
    if !added.success() {
        bail!("git add failed");
    }
    let one = |output: &str| -> Result<String> {
        let attr = format!(
            "{}#nixosConfigurations.{name}.config.system.build.{output}",
            repo.display()
        );
        let built = Command::new("nix")
            .args(["build", "--no-link", "--print-out-paths", &attr])
            .stderr(std::process::Stdio::inherit())
            .output()
            .context("running nix")?;
        if !built.status.success() {
            bail!("building {output} failed; nothing was erased");
        }
        Ok(String::from_utf8(built.stdout)?.trim().to_string())
    };
    Ok((one("diskoScript")?, one("toplevel")?))
}

fn pools(facts: &Facts) -> Vec<&'static str> {
    if facts.disks.data.is_empty() {
        vec!["tank"]
    } else {
        vec!["tank", "data"]
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A directory of this run's own, in memory where there is one, holding keys
/// only while the install runs
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self> {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join(format!("commonty-{}", hex(&random::<8>()?)));
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }

    fn random_key(&self, name: &str) -> Result<PathBuf> {
        let path = self.0.join(name);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?
            .write_all(&random::<32>()?)?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(check_name("node-1").is_ok());
        for bad in ["", "1node", "Node", "node-", "a.b", &"a".repeat(33)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}

use super::machine::{self, Machine};
use super::{finish, lan, ticket};
use crate::install::ssh::Target;
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(clap::Args)]
pub struct Install {
    /// The box's name, which is also its host name. Left out, a new one that
    /// says nothing of whose it is or where: box-7f3a
    #[arg(long)]
    pub name: Option<String>,
    /// user@address of a machine booted from the installer. Left out, the
    /// network is searched for one booted from a stick written here
    #[arg(requires = "fingerprint")]
    pub host: Option<String>,
    /// The machine's host key fingerprint, as its screen shows it (SHA256:...)
    #[arg(long, requires = "host")]
    pub fingerprint: Option<String>,
    /// The admin's key: to log in with, and to sign to the unlock service
    #[arg(short = 'i', long)]
    pub identity: Option<String>,
    /// Where to keep the installer's host key once it is trusted
    #[arg(long, default_value = ".commonty-known-hosts")]
    pub known_hosts: String,
    /// The disk for the system pool, as `probe` names it. Left out, the machine
    /// must have exactly one that could be it. More than one: the rest are data
    /// disks
    #[arg(long = "system-disk")]
    pub system: Vec<String>,
    /// A data disk, a pool of its own (data0, data1, ...): never mirrored or
    /// striped, storage keeps its copies across disks and boxes. Repeat
    #[arg(long = "data-disk")]
    pub data: Vec<String>,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
    /// Where the box will be, as America/New_York: it restarts for updates at
    /// night there. This machine's own time zone if unset
    #[arg(long)]
    pub time_zone: Option<String>,
    /// The unlock service. fleet.json's unlockUrl if unset
    #[arg(long)]
    pub url: Option<String>,
    /// Do not ask before erasing
    #[arg(long)]
    pub yes: bool,
    /// Where what the disks hold is backed up, when they hold anything: a
    /// machine holding data is not installed over until it is backed up
    /// elsewhere and a restore of it has been tested
    #[arg(long, value_name = "WHERE", requires = "restore_tested")]
    pub backed_up: Option<String>,
    /// That restoring from that backup has been tried, and worked
    #[arg(long, requires = "backed_up")]
    pub restore_tested: bool,
    /// Nothing on the disks is worth keeping (a failed install, say)
    #[arg(long, conflicts_with = "backed_up")]
    pub nothing_to_keep: bool,
    /// Stop once installed: no restart, enrolling or commit
    #[arg(long)]
    pub only_install: bool,
    /// A test machine: allow it to be under the minimum sizes
    #[arg(long)]
    pub test_machine: bool,
    /// Install these instead of building: the partitioning script and the system
    #[arg(long, num_args = 2, value_names = ["DISKO", "SYSTEM"])]
    pub store_paths: Option<Vec<String>>,
}

/// How long to look for an installer, before giving up
const LOOK: Duration = Duration::from_secs(30 * 60);

fn target(args: &Install, work: &Scratch) -> Result<Target> {
    if let (Some(host), Some(fingerprint)) = (&args.host, &args.fingerprint) {
        return Ok(Target {
            host: host.clone(),
            identity: args.identity.clone(),
            fingerprint: fingerprint.clone(),
            known_hosts: args.known_hosts.clone(),
        });
    }
    let tickets = ticket::good()?;
    if tickets.is_empty() {
        bail!("write a stick first (`commonty stick`), or give the machine's address and --fingerprint");
    }
    println!("looking for the new machine: boot it from the stick, with a network cable in");
    let began = Instant::now();
    loop {
        let found = lan::installers(&tickets, args.identity.as_deref(), &work.0.join("looking"))?;
        match found.as_slice() {
            [] if began.elapsed() < LOOK => std::thread::sleep(Duration::from_secs(5)),
            [] => bail!("no machine booted from a stick of ours was found"),
            [(address, fingerprint)] => {
                println!("found it at {address}");
                return Ok(Target {
                    host: format!("root@{address}"),
                    identity: args.identity.clone(),
                    fingerprint: fingerprint.clone(),
                    known_hosts: args.known_hosts.clone(),
                });
            }
            more => bail!(
                "{} machines are booted from sticks of ours: name one, with its --fingerprint ({})",
                more.len(),
                more.iter()
                    .map(|(a, f)| format!("{a} {f}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// fleet/boxes/<name>.json, which os/base/box.nix reads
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
    /// where the box is, for the hours it may restart in
    #[serde(default = "utc")]
    pub time_zone: String,
    /// what else the admin wrote there, such as `importance` (the release
    /// order) or `storage`: kept as it is when the box is installed again
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

fn utc() -> String {
    "UTC".into()
}

/// A zone this machine's own table has, so a slip is not silently UTC
fn check_zone(zone: &str) -> Result<()> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_+-/".contains(c);
    if zone.is_empty() || zone.starts_with('/') || !zone.chars().all(plain) {
        bail!("{zone:?} is not a time zone");
    }
    let table = Path::new("/usr/share/zoneinfo");
    let table = if table.is_dir() {
        table
    } else {
        Path::new("/etc/zoneinfo")
    };
    if table.is_dir() && !table.join(zone).is_file() {
        bail!("there is no time zone {zone}");
    }
    Ok(())
}

fn here() -> String {
    Command::new("timedatectl")
        .args(["show", "--property=Timezone", "--value"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|z| !z.is_empty())
        .unwrap_or_else(utc)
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
    let name = match &args.name {
        Some(name) => name.clone(),
        None => opaque_name(&args.repo, random::<2>)?,
    };
    check_name(&name)?;
    let identity = match (&args.identity, args.only_install) {
        (Some(identity), _) => identity.clone(),
        (None, true) => String::new(),
        (None, false) => bail!("name your key with -i: it signs the box to the unlock service"),
    };
    let work = Scratch::new()?;
    let target = target(args, &work)?;
    let machine = machine::probe(&target)?;
    let mut problems = machine.problems(args.test_machine);
    let system = if args.system.is_empty() && problems.is_empty() {
        vec![machine.only_system_disk(args.test_machine)?]
    } else {
        args.system.clone()
    };
    // no RAID inside a box: the first system disk alone is the system's, any
    // more are data disks, each a pool of its own (os/base/disks)
    let (system, data) = {
        let mut system = system;
        let more = system.split_off(system.len().min(1));
        (system, [more, args.data.clone()].concat())
    };
    problems.extend(machine.disk_problems(&system, &data, args.test_machine));
    if !problems.is_empty() {
        bail!("nothing was erased:\n  {}", problems.join("\n  "));
    }
    if machine.pcr_bank() == Some("sha1") {
        println!("note: {}", machine::OLD_BANK);
    }
    confirm(args, &name, &target, &system, &data, &machine)?;

    let facts_file = args
        .repo
        .join(FLEET)
        .join("boxes")
        .join(format!("{name}.json"));
    let mut facts = write_facts(args, &facts_file, &system, &data, &machine)?;
    let (disko, system) = match &args.store_paths {
        Some(paths) => (paths[0].clone(), paths[1].clone()),
        None => build(&args.repo, &name)?,
    };

    let mut command = Command::new("nixos-anywhere");
    command.args([
        "--phases",
        "disko,install",
        "--store-paths",
        &disko,
        &system,
    ]);
    for option in target.options() {
        command.args(["--ssh-option", &option]);
    }
    if let Some(identity) = &target.identity {
        command.args(["-i", identity]);
    }
    for pool in pools(&facts) {
        let key = work.random_key(&pool)?;
        command
            .arg("--disk-encryption-keys")
            .arg(format!("/run/commonty/{pool}.key"))
            .arg(key);
    }
    command.arg(&target.host);
    // nothing to type from here on, and with a terminal on its input it would
    // take that terminal over
    command.stdin(std::process::Stdio::null());
    let status = command.status().context("running nixos-anywhere")?;
    if !status.success() {
        bail!("the install failed ({status}); it is safe to run again");
    }
    // a disk's serial number says whose it is: the facts name the new
    // partitions' random ids instead, which the built system never uses
    facts.disks = partitions(
        &target.script(&list_partitions(&facts.disks)?)?,
        &facts.disks,
    )?;
    save_facts(&facts_file, &facts)?;
    // the pools leave the installer's throwaway keys for the box's own
    target.script("set -e\nnixos-enter --root /mnt -c commonty-install-key >&2\n")?;
    // a claim ticket the stick carries goes to the box: its agent offers it
    // and the app that signed it adds the box (no code)
    target.script(CLAIM)?;
    keep_recovery_copy(args, &name, &target)?;
    keep_host_key(args, &name, &target)?;
    let boots = target.script(BOOT_FROM_DISK);
    // an exported pool imports at the next boot without being forced
    target.script("set -e\nsync\numount -R /mnt\nzpool export -a\n")?;
    println!("{name} is installed");
    if args.only_install {
        return Ok(());
    }
    match boots {
        Ok(_) => println!("restarting into it: the stick can stay in"),
        Err(_) => println!("restarting: take the stick out when the screen goes dark"),
    }
    target.script("nohup sh -c 'sleep 3; systemctl reboot' >/dev/null 2>&1 </dev/null &\n")?;
    finish::run(&finish::Finish {
        name,
        identity,
        repo: args.repo.clone(),
        url: args.url.clone(),
    })
}

/// Make the firmware start the disk just installed, before anything else
const BOOT_FROM_DISK: &str = r#"set -eu
esp=$(readlink -f "$(findmnt -no SOURCE /mnt/boot)")
disk=/dev/$(lsblk -dno PKNAME "$esp")
part=$(cat "/sys/class/block/$(basename "$esp")/partition")
loader='\EFI\BOOT\BOOTX64.EFI'
if [ "$(uname -m)" = aarch64 ]; then loader='\EFI\BOOT\BOOTAA64.EFI'; fi
ours() { efibootmgr | sed -n 's/^Boot\([0-9A-F]\{4\}\)\*\{0,1\} Commonty.*/\1/p'; }
for old in $(ours); do efibootmgr -q -b "$old" -B; done
efibootmgr -q --create --disk "$disk" --part "$part" --label Commonty --loader "$loader"
efibootmgr -q --bootnext "$(ours | head -n1)"
"#;

/// The box's own SSH key, made on it now rather than at its first boot, so its
/// public half comes back over the connection already trusted
fn keep_host_key(args: &Install, name: &str, target: &Target) -> Result<()> {
    let public = target.script(
        "set -e\nk=/mnt/etc/ssh/ssh_host_ed25519_key\nmkdir -p /mnt/etc/ssh\n\
         [ -e $k ] || ssh-keygen -q -t ed25519 -N '' -C '' -f $k\ncat $k.pub\n",
    )?;
    let key = lan::key_of(&public).context("the box made no host key")?;
    let path = args
        .repo
        .join(FLEET)
        .join("boxes")
        .join(format!("{name}.hostkey"));
    fs::write(&path, key + "\n")?;
    println!("wrote {}", path.display());
    Ok(())
}

/// The box's disk key, encrypted to the recovery key, kept in the repository
/// too: a damaged boot partition then loses nothing
fn keep_recovery_copy(args: &Install, name: &str, target: &Target) -> Result<()> {
    let copy = target.script(
        "set -e\nf=/mnt/boot/commonty/unlock/recovery.age\nif [ -e $f ]; then base64 -w0 $f; fi\n",
    )?;
    if !copy.is_empty() {
        crate::install::enrol::write_recovery(&args.repo, name, &copy)?;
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

fn confirm(
    args: &Install,
    name: &str,
    target: &Target,
    system: &[String],
    data: &[String],
    machine: &Machine,
) -> Result<()> {
    println!(
        "Everything on these disks of {} will be erased:",
        target.address()
    );
    for id in system.iter().chain(data) {
        let disk = machine
            .disks
            .iter()
            .find(|d| &d.id == id)
            .context("disk gone")?;
        let holds = if disk.holds.is_empty() {
            "no filesystem found".to_string()
        } else {
            format!("holds {}", disk.holds)
        };
        println!(
            "  {id}  {} GB  {}  ({holds})",
            disk.bytes / 1_000_000_000,
            disk.model
        );
    }
    let holding: Vec<&str> = system
        .iter()
        .chain(data)
        .filter(|id| {
            machine
                .disks
                .iter()
                .any(|d| &d.id == *id && !d.holds.is_empty())
        })
        .map(String::as_str)
        .collect();
    let said = args.backed_up.is_some() || args.nothing_to_keep;
    let gate = data_gate(
        &holding,
        args.backed_up.as_deref(),
        args.restore_tested,
        args.nothing_to_keep,
    );
    match gate {
        Ok(Some(line)) => println!("{line}"),
        Ok(None) => {}
        // nothing said about a backup: the member may still skip it, once
        // warned and each disk's size typed (device-backups.md, the
        // installer); a script without a terminal cannot
        Err(refusal) if !said && !args.yes => {
            let held: Vec<(&str, u64)> = machine
                .disks
                .iter()
                .filter(|d| holding.contains(&d.id.as_str()))
                .map(|d| (d.id.as_str(), d.bytes))
                .collect();
            let typed = ask_sizes(&held).map_err(|_| refusal)?;
            skip_confirmed(&held, &typed)?;
            println!("You skipped the backup of {}: it cannot be brought back.", holding.join(", "));
        }
        Err(refusal) => return Err(refusal),
    }
    if let Some(found) = &machine.firmware {
        println!("firmware {found}");
        if found.contains("newer firmware is published") {
            println!("note: {}", machine::FIRMWARE);
        }
    }
    // nothing on the machine says how it is set: only someone at it can look
    println!("note: {}", machine::POWER);
    if args.yes {
        return Ok(());
    }
    print!("It will be called {name}. Type that to go on: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    if line.trim() != name {
        bail!("nothing was erased");
    }
    Ok(())
}

/// The skip: one typed answer per disk holding data, each the size shown for
/// that disk ("512 GB"); anything else erases nothing
fn skip_confirmed(disks: &[(&str, u64)], typed: &[String]) -> Result<()> {
    if disks.is_empty() || typed.len() != disks.len() {
        bail!("nothing was erased: type the size of every disk that holds something");
    }
    let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase();
    for ((id, bytes), t) in disks.iter().zip(typed) {
        let shown = commonty_backup::permit::shown_size(*bytes);
        if norm(t) != norm(&shown) {
            bail!("nothing was erased: the size typed for {id} is not {shown}");
        }
    }
    Ok(())
}

fn ask_sizes(disks: &[(&str, u64)]) -> Result<Vec<String>> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        bail!("no terminal to ask on");
    }
    println!("There is no backup of what these disks hold. Erasing them cannot be undone.");
    let mut typed = Vec::new();
    for (id, bytes) in disks {
        print!(
            "To erase {id} without a backup, type its size ({}): ",
            commonty_backup::permit::shown_size(*bytes)
        );
        std::io::stdout().flush()?;
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        typed.push(line.trim().to_string());
    }
    Ok(typed)
}

/// A machine holding data is installed over only once the admin says where it
/// is backed up and that a restore from there worked, or that nothing on it is
/// worth keeping. What is said is shown back; nothing can check it from here
fn data_gate(
    holding: &[&str],
    backed_up: Option<&str>,
    restore_tested: bool,
    nothing_to_keep: bool,
) -> Result<Option<String>> {
    if holding.is_empty() {
        return Ok(None);
    }
    if nothing_to_keep {
        return Ok(Some(format!(
            "You said nothing on {} is worth keeping.",
            holding.join(", ")
        )));
    }
    match backed_up {
        Some(place) if restore_tested && !place.trim().is_empty() => Ok(Some(format!(
            "You said what {} holds is backed up at {place}, and a restore from there worked.",
            holding.join(", ")
        ))),
        _ => bail!(
            "nothing was erased: {} already holds something. Back it up elsewhere and test \
             restoring it, then say so with --backed-up <where> --restore-tested; or, if \
             nothing on it is worth keeping, --nothing-to-keep",
            holding.join(", ")
        ),
    }
}

fn write_facts(
    args: &Install,
    path: &Path,
    system: &[String],
    data: &[String],
    machine: &Machine,
) -> Result<Facts> {
    let old: Option<Facts> = match fs::read_to_string(path) {
        Ok(old) => Some(serde_json::from_str(&old)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    // a box installed again keeps its id, and its time zone unless told
    let host_id = match &old {
        Some(old) => old.host_id.clone(),
        None => hex(&random::<4>()?),
    };
    let (old_zone, more) = match old {
        Some(o) => (Some(o.time_zone), o.more),
        None => (None, Default::default()),
    };
    let time_zone = args.time_zone.clone().or(old_zone).unwrap_or_else(here);
    check_zone(&time_zone)?;
    let facts = Facts {
        system: format!("{}-linux", machine.arch),
        host_id,
        disks: Disks {
            system: system.to_vec(),
            data: data.to_vec(),
        },
        initrd_modules: machine.modules.iter().cloned().collect(),
        pcr_bank: machine.pcr_bank().context("no boot measurements")?.into(),
        time_zone,
        more,
    };
    save_facts(path, &facts)?;
    Ok(facts)
}

fn save_facts(path: &Path, facts: &Facts) -> Result<()> {
    fs::create_dir_all(path.parent().context("no parent")?)?;
    fs::write(path, serde_json::to_string_pretty(facts)? + "\n")?;
    println!("wrote {}", path.display());
    Ok(())
}

/// The name of the partition each disk was given (os/base/disks), as disko labels it
fn labels(disks: &Disks) -> Vec<(&String, String)> {
    disks
        .system
        .iter()
        .enumerate()
        .map(|(i, d)| (d, format!("disk-tank{i}-zfs")))
        .chain(
            disks
                .data
                .iter()
                .enumerate()
                .map(|(i, d)| (d, format!("disk-data{i}-zfs"))),
        )
        .collect()
}

/// A script printing each disk, then its partitions' labels and random ids
fn list_partitions(disks: &Disks) -> Result<String> {
    let mut out = String::from("set -eu\nudevadm settle\n");
    for (disk, _) in labels(disks) {
        if !disk.starts_with("/dev/") || disk.contains(['\'', '\n']) {
            bail!("{disk:?} is not a disk's path");
        }
        out.push_str(&format!(
            "echo 'disk {disk}'\nlsblk -nro PARTLABEL,PARTUUID '{disk}'\n"
        ));
    }
    Ok(out)
}

/// The disks as /dev/disk/by-partuuid paths of their zfs partitions, from
/// what `list_partitions` printed
fn partitions(listed: &str, disks: &Disks) -> Result<Disks> {
    let mut found: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in listed.lines() {
        if let Some(disk) = line.strip_prefix("disk ") {
            found.push((disk.into(), Vec::new()));
        } else if let (Some((_, parts)), Some((label, id))) =
            (found.last_mut(), line.trim().split_once(' '))
        {
            parts.push((label.into(), id.trim().into()));
        }
    }
    let uuid = |id: &str| {
        id.len() == 36
            && id.chars().enumerate().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_hexdigit() && !c.is_ascii_uppercase(),
            })
    };
    let mut paths = Vec::new();
    for (disk, label) in labels(disks) {
        let parts = found
            .iter()
            .find(|(d, _)| d == disk)
            .map(|(_, p)| p)
            .with_context(|| format!("{disk} was not listed"))?;
        let ids: Vec<&String> = parts
            .iter()
            .filter(|(l, _)| *l == label)
            .map(|(_, id)| id)
            .collect();
        match ids.as_slice() {
            [id] if uuid(id) => paths.push(format!("/dev/disk/by-partuuid/{id}")),
            _ => bail!("{disk} has no one partition {label} with a random id"),
        }
    }
    let data = paths.split_off(disks.system.len());
    Ok(Disks {
        system: paths,
        data,
    })
}

/// A name for a new box that says nothing of whose it is or where, unlike any
/// in the repository. The owner's own label for it comes with accounts, kept
/// where only they see it
fn opaque_name(repo: &Path, mut draw: impl FnMut() -> Result<[u8; 2]>) -> Result<String> {
    for _ in 0..1000 {
        let name = format!("box-{}", hex(&draw()?));
        let taken = ["json", "key", "recipient", "hostkey"]
            .iter()
            .map(|kind| {
                repo.join(FLEET)
                    .join("boxes")
                    .join(format!("{name}.{kind}"))
            })
            .chain([
                repo.join(FLEET)
                    .join("secrets")
                    .join(format!("{name}.yaml")),
                repo.join(FLEET)
                    .join("recovery")
                    .join(format!("{name}.age")),
            ])
            .any(|f| f.exists());
        if !taken {
            println!("the new box is called {name}");
            return Ok(name);
        }
    }
    bail!("no free name for a new box: give one with --name")
}

/// Build what to install. The flake sees only files git knows.
fn build(repo: &Path, name: &str) -> Result<(String, String)> {
    let added = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "add",
            "--intent-to-add",
            &format!("{FLEET}/boxes/{name}.json"),
        ])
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
            .args(["--extra-experimental-features", "nix-command flakes"])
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

/// The system's pool, then one per data disk: no RAID inside a box, storage
/// keeps its copies across disks and boxes (os/base/disks)
fn pools(facts: &Facts) -> Vec<String> {
    std::iter::once("tank".to_string())
        .chain((0..facts.disks.data.len()).map(|i| format!("data{i}")))
        .collect()
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A directory of this run's own, in memory where there is one, holding keys
/// only while the install runs
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new() -> Result<Self> {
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

/// The stick's claim ticket, if it carries one, into the installed system
const CLAIM: &str = "set -e\n\
if [ -r /iso/commonty-claim ]; then\n\
  install -d -m 0700 -o root -g root /mnt/var/lib/commonty-claim\n\
  install -m 0600 -o root -g root /iso/commonty-claim /mnt/var/lib/commonty-claim/ticket.json\n\
  echo 'the claim ticket went with it' >&2\n\
fi\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_holding_data_is_erased_only_once_it_is_said_to_be_safe() {
        let held = ["/dev/disk/by-id/a"];
        assert_eq!(data_gate(&[], None, false, false).unwrap(), None);
        let refused = data_gate(&held, None, false, false)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("nothing was erased") && refused.contains("--backed-up"),
            "{refused}"
        );
        // a place without a tested restore is not enough, nor an empty place
        assert!(data_gate(&held, Some("the NAS"), false, false).is_err());
        assert!(data_gate(&held, Some(" "), true, false).is_err());
        let said = data_gate(&held, Some("the NAS"), true, false)
            .unwrap()
            .unwrap();
        assert!(
            said.contains("the NAS") && said.contains("restore"),
            "{said}"
        );
        assert!(data_gate(&held, None, false, true)
            .unwrap()
            .unwrap()
            .contains("nothing"));
    }

    #[test]
    fn a_skipped_backup_needs_every_disks_size_typed() {
        let disks = [("/dev/disk/by-id/a", 512_110_190_592), ("/dev/disk/by-id/b", 2_000_398_934_016)];
        let ok = |t: &[&str]| skip_confirmed(&disks, &t.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(ok(&["512 GB", "2 TB"]).is_ok());
        assert!(ok(&["512gb", " 2 tb "]).is_ok(), "case and spaces do not matter");
        assert!(ok(&["512 GB"]).is_err(), "every disk");
        assert!(ok(&["512 GB", "1 TB"]).is_err(), "the right size for the right disk");
        assert!(ok(&["yes", "yes"]).is_err());
        assert!(skip_confirmed(&[], &[]).is_err(), "nothing to skip is not a skip");
    }

    #[test]
    fn facts_the_install_does_not_write_are_kept() {
        let text = r#"{"system":"x86_64-linux","hostId":"1","disks":{"system":[],"data":[]},
            "initrdModules":[],"importance":5,"storage":{"region":"r"}}"#;
        let facts: Facts = serde_json::from_str(text).unwrap();
        assert_eq!(facts.more["importance"], 5);
        let again = serde_json::to_value(&facts).unwrap();
        assert_eq!(again["storage"]["region"], "r");
        assert_eq!(again["timeZone"], "UTC");
    }

    #[test]
    fn a_zone_is_a_name_not_a_path() {
        assert!(check_zone("UTC").is_ok());
        for bad in ["", "/etc/passwd", "../../etc/passwd", "America/New York"] {
            assert!(check_zone(bad).is_err(), "{bad}");
        }
    }

    fn two(system: &[&str], data: &[&str]) -> Disks {
        Disks {
            system: system.iter().map(|d| d.to_string()).collect(),
            data: data.iter().map(|d| d.to_string()).collect(),
        }
    }

    #[test]
    fn facts_name_each_disk_by_its_zfs_partitions_random_id() {
        let disks = two(
            &["/dev/disk/by-id/ata-A_SERIAL1"],
            &["/dev/disk/by-id/ata-B_SERIAL2"],
        );
        let script = list_partitions(&disks).unwrap();
        assert!(script.contains("lsblk -nro PARTLABEL,PARTUUID '/dev/disk/by-id/ata-A_SERIAL1'"));
        let listed = "disk /dev/disk/by-id/ata-A_SERIAL1\n \n\
disk-tank0-boot b83f9242-8f21-4689-a9d2-f42aac60a9cc\n\
disk-tank0-zfs 2b78d28e-f567-4f12-91f3-fef280928460\n\
disk /dev/disk/by-id/ata-B_SERIAL2\n \n\
disk-data0-zfs 0c9e6a5e-1f6b-4d1e-9d7e-2a1b3c4d5e6f\n";
        let found = partitions(listed, &disks).unwrap();
        assert_eq!(
            found,
            two(
                &["/dev/disk/by-partuuid/2b78d28e-f567-4f12-91f3-fef280928460"],
                &["/dev/disk/by-partuuid/0c9e6a5e-1f6b-4d1e-9d7e-2a1b3c4d5e6f"]
            )
        );
        let text = serde_json::to_string(&found).unwrap();
        assert!(
            !text.contains("by-id") && !text.contains("SERIAL"),
            "{text}"
        );
    }

    #[test]
    fn a_disk_without_its_one_partition_is_an_error() {
        let disks = two(&["/dev/disk/by-id/a", "/dev/disk/by-id/b"], &[]);
        let one = "disk /dev/disk/by-id/a\ndisk-tank0-zfs 2b78d28e-f567-4f12-91f3-fef280928460\n";
        // b not listed; then listed with the other disk's label; then a bad id
        assert!(partitions(one, &disks).is_err());
        let wrong = format!(
            "{one}disk /dev/disk/by-id/b\ndisk-tank0-zfs 3b78d28e-f567-4f12-91f3-fef280928460\n"
        );
        assert!(partitions(&wrong, &disks).is_err());
        let bad = format!("{one}disk /dev/disk/by-id/b\ndisk-tank1-zfs not-a-uuid\n");
        assert!(partitions(&bad, &disks).is_err());
        let good = format!(
            "{one}disk /dev/disk/by-id/b\ndisk-tank1-zfs 3b78d28e-f567-4f12-91f3-fef280928460\n"
        );
        assert_eq!(partitions(&good, &disks).unwrap().system.len(), 2);
        assert!(list_partitions(&two(&["/dev/x'; reboot; '"], &[])).is_err());
        assert!(list_partitions(&two(&["sda"], &[])).is_err());
    }

    #[test]
    fn a_new_box_gets_a_name_no_other_has() {
        let repo = std::env::temp_dir().join(format!("commonty-names-{}", std::process::id()));
        fs::create_dir_all(repo.join(FLEET).join("boxes")).unwrap();
        fs::create_dir_all(repo.join(FLEET).join("secrets")).unwrap();
        fs::write(repo.join(FLEET).join("boxes/box-7f3a.json"), "{}").unwrap();
        fs::write(repo.join(FLEET).join("secrets/box-0001.yaml"), "").unwrap();
        let mut draws = [[0x7f, 0x3a], [0x00, 0x01], [0xbe, 0xef]].into_iter();
        let name = opaque_name(&repo, || Ok(draws.next().unwrap())).unwrap();
        assert_eq!(name, "box-beef");
        assert!(check_name(&name).is_ok());
        assert!(opaque_name(&repo, || Ok([0x7f, 0x3a])).is_err());
        let fresh = opaque_name(&repo, random::<2>).unwrap();
        assert!(fresh.len() == 8 && fresh.starts_with("box-"), "{fresh}");
    }

    #[test]
    fn names() {
        assert!(check_name("node-1").is_ok());
        for bad in ["", "1node", "Node", "node-", "a.b", &"a".repeat(33)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}

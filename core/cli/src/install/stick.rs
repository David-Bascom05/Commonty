//! `commonty stick`: build the installer from this repository, give it a new
//! ticket, write it to a USB stick and read it back
use super::ticket;
use crate::install::Scratch;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(clap::Args)]
pub struct Stick {
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// The stick, where more than one is plugged in
    #[arg(long)]
    device: Option<String>,
    /// Write the image to a file and stop
    #[arg(long)]
    image: Option<PathBuf>,
    /// A claim ticket the Commonty app signed (Settings, Developer, Claim
    /// ticket): the box installed from this stick is added to that account
    /// by the app, with no code
    #[arg(long)]
    claim: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Listing {
    blockdevices: Vec<Block>,
}

#[derive(Deserialize, Debug)]
struct Block {
    path: String,
    size: u64,
    #[serde(default)]
    tran: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    fstype: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    mountpoint: Option<String>,
    #[serde(default)]
    children: Vec<Block>,
}

/// The USB disks, or the one asked for if it is one of them: nothing else is
/// ever written
fn pick(listing: &str, asked: Option<&str>) -> Result<Block> {
    let listing: Listing = serde_json::from_str(listing).context("lsblk's answer")?;
    let mut sticks: Vec<Block> = listing
        .blockdevices
        .into_iter()
        .filter(|b| b.tran.as_deref() == Some("usb") && b.size > 0)
        .collect();
    if let Some(asked) = asked {
        sticks.retain(|b| b.path == asked);
        if sticks.is_empty() {
            bail!("{asked} is not a USB disk");
        }
    }
    match sticks.len() {
        0 => bail!("plug in a USB stick"),
        1 => Ok(sticks.remove(0)),
        _ => bail!(
            "more than one USB disk: name one with --device ({})",
            sticks
                .iter()
                .map(|b| b.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn build(repo: &Path) -> Result<PathBuf> {
    println!("building the installer");
    let attr = format!("{}#installer", repo.display());
    let built = Command::new("nix")
        .args(["--extra-experimental-features", "nix-command flakes"])
        .args(["build", "--no-link", "--print-out-paths", &attr])
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("running nix")?;
    if !built.status.success() {
        bail!("building the installer failed");
    }
    let iso = PathBuf::from(String::from_utf8(built.stdout)?.trim()).join("iso");
    for entry in fs::read_dir(&iso)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "iso") {
            return Ok(path);
        }
    }
    bail!("there is no image in {}", iso.display())
}

/// A copy of the image carrying a new ticket, bootable as before
fn with_ticket(iso: &Path, out: &Path, claim: Option<&Path>) -> Result<()> {
    if let Some(claim) = claim {
        check_claim(&fs::read_to_string(claim).with_context(|| format!("reading {}", claim.display()))?)?;
    }
    let at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let file = out.with_extension(format!("{at}.ticket"));
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)?
        .write_all(ticket::make()?.as_bytes())?;
    // the image carries the ticket: made readable by its maker alone
    let status = owner_only("xorriso")
        .arg("-indev")
        .arg(iso)
        .arg("-outdev")
        .arg(out)
        .arg("-map")
        .arg(&file)
        .arg("/commonty-ticket")
        .args(claim.map(|c| vec!["-map".into(), c.as_os_str().to_owned(), "/commonty-claim".into()]).unwrap_or_default())
        .args(["-boot_image", "any", "replay"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .context("running xorriso")?;
    fs::remove_file(&file)?;
    if !status.success() {
        bail!("putting the ticket on the image failed");
    }
    Ok(())
}

/// A claim ticket as the app writes it (core/control/worker/src/ticket.rs):
/// whole and unexpired; the controller checks its signature against the
/// names log when the box offers it
pub fn check_claim(text: &str) -> Result<()> {
    #[derive(Deserialize)]
    struct Ticket {
        id: String,
        expires: u64,
        secret: String,
        signature: String,
    }
    #[derive(Deserialize)]
    struct Offer {
        ticket: Ticket,
        secret: String,
    }
    let o: Offer = serde_json::from_str(text).context("not a claim ticket")?;
    let t = o.ticket;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    if t.signature.len() != 128 || t.id.len() != 64 || t.secret.len() != 64 || o.secret.len() != 64 {
        bail!("not a whole claim ticket");
    }
    if t.expires <= now || t.expires > now + 7 * 24 * 60 * 60 {
        bail!("the claim ticket has expired: make a new one in the app");
    }
    Ok(())
}

/// `program`, with whatever it creates closed to everyone else
fn owner_only(program: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", "umask 077; exec \"$0\" \"$@\"", program]);
    command
}

fn sudo(args: &[&str]) -> Result<()> {
    let status = Command::new("sudo")
        .args(args)
        .status()
        .context("running sudo")?;
    if !status.success() {
        bail!("`sudo {}` failed", args.join(" "));
    }
    Ok(())
}

pub fn run(args: &Stick) -> Result<()> {
    if let Some(image) = &args.image {
        if image.exists() {
            bail!("{} is already there", image.display());
        }
        with_ticket(&build(&args.repo)?, image, args.claim.as_deref())?;
        println!("wrote {}", image.display());
        return Ok(());
    }

    let lsblk = Command::new("lsblk")
        .args(["--json", "--bytes", "--output"])
        .arg("PATH,SIZE,TRAN,MODEL,FSTYPE,LABEL,MOUNTPOINT")
        .output()
        .context("running lsblk")?;
    let stick = pick(&String::from_utf8(lsblk.stdout)?, args.device.as_deref())?;
    println!(
        "Everything on this stick will be erased:\n  {}  {} GB  {}",
        stick.path,
        stick.size / 1_000_000_000,
        stick.model.as_deref().unwrap_or("")
    );
    for part in &stick.children {
        println!(
            "    {}  {} {}",
            part.path,
            part.fstype.as_deref().unwrap_or("unknown"),
            part.label.as_deref().unwrap_or("")
        );
    }
    print!("Type erase to go on: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    if line.trim() != "erase" {
        bail!("nothing was written");
    }

    // a directory of this run's own, closed to others and gone afterwards
    let work = Scratch::new()?;
    let image = work.0.join("installer.iso");
    with_ticket(&build(&args.repo)?, &image, args.claim.as_deref())?;
    write(&image, &stick)?;
    println!("the stick is ready, and installs for 7 days");
    Ok(())
}

fn write(image: &Path, stick: &Block) -> Result<()> {
    let image = image.to_str().context("the image's path")?;
    for mounted in std::iter::once(stick)
        .chain(&stick.children)
        .filter(|b| b.mountpoint.is_some())
    {
        sudo(&["umount", &mounted.path])?;
    }
    println!("writing: the numbers are what has reached the stick");
    sudo(&[
        "dd",
        &format!("if={image}"),
        &format!("of={}", stick.path),
        "bs=4M",
        "oflag=direct",
        "conv=fsync",
        "status=progress",
    ])?;
    println!("reading it back");
    sudo(&["blockdev", "--flushbufs", &stick.path])?;
    let length = fs::metadata(image)?.len().to_string();
    sudo(&["cmp", "-n", &length, image, &stick.path])
        .context("the stick does not hold what was written")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = r#"{"blockdevices":[
        {"path":"/dev/nvme0n1","size":1000,"tran":"nvme","children":[]},
        {"path":"/dev/sda","size":30000000000,"tran":"usb","model":"Stick"},
        {"path":"/dev/sdb","size":0,"tran":"usb"}]}"#;

    #[test]
    fn what_is_made_with_the_ticket_is_its_makers_alone() {
        use std::os::unix::fs::PermissionsExt;
        let work = Scratch::new().unwrap();
        let file = work.0.join("made");
        assert!(owner_only("touch").arg(&file).status().unwrap().success());
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }

    #[test]
    fn only_a_usb_disk_is_ever_picked() {
        assert_eq!(pick(LISTING, None).unwrap().path, "/dev/sda");
        assert_eq!(pick(LISTING, Some("/dev/sda")).unwrap().path, "/dev/sda");
        assert!(pick(LISTING, Some("/dev/nvme0n1")).is_err());
        assert!(pick(r#"{"blockdevices":[]}"#, None).is_err());
        let two = LISTING.replace(r#""size":0"#, r#""size":5"#);
        assert!(pick(&two, None).is_err());
    }
}

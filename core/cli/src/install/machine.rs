use crate::install::ssh::Target;
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::fmt::Write;

pub const MIN_THREADS: u64 = 4;
// "8 GB": what Linux sees is a little under what is fitted
pub const MIN_MEMORY: u64 = 7_500_000_000;
pub const MIN_SYSTEM_DISK: u64 = 128_000_000_000;

#[derive(Debug, Default)]
pub struct Disk {
    pub id: String,
    pub bytes: u64,
    /// mounted somewhere: the installer's own stick, usually
    pub in_use: bool,
    pub model: String,
    /// the kinds of filesystem found on it
    pub holds: String,
}

#[derive(Debug, Default)]
pub struct Machine {
    pub arch: String,
    pub uefi: bool,
    pub setup_mode: bool,
    pub tpm2: bool,
    pub pcr_banks: BTreeSet<String>,
    pub threads: u64,
    pub memory: u64,
    pub wired: Vec<String>,
    pub modules: BTreeSet<String>,
    pub disks: Vec<Disk>,
    /// what the installer found about newer firmware, where it looked
    pub firmware: Option<String>,
}

pub fn probe(target: &Target) -> Result<Machine> {
    target.pin()?;
    parse(&target.script(include_str!("probe.sh"))?)
}

pub fn parse(text: &str) -> Result<Machine> {
    let mut m = Machine::default();
    for line in text.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "arch" => m.arch = value.into(),
            "uefi" => m.uefi = value == "1",
            "setup-mode" => m.setup_mode = value == "1",
            "tpm" => m.tpm2 = value == "2",
            "pcr" => {
                m.pcr_banks.insert(value.into());
            }
            "threads" => m.threads = value.parse().context("threads")?,
            "memory" => m.memory = value.parse().context("memory")?,
            "wired" => m.wired.push(value.into()),
            "firmware" => m.firmware = Some(value.chars().filter(|c| !c.is_control()).collect()),
            "module" => {
                m.modules.insert(value.into());
            }
            "disk" => {
                let mut parts = value.splitn(4, ' ');
                let mut next = || parts.next().context("a disk line is short");
                m.disks.push(Disk {
                    id: next()?.into(),
                    bytes: next()?.parse().context("disk size")?,
                    in_use: next()? == "1",
                    model: parts.next().unwrap_or("").into(),
                    holds: String::new(),
                });
            }
            "holds" => {
                let (id, kinds) = value.split_once(' ').context("a holds line is short")?;
                if let Some(d) = m.disks.iter_mut().find(|d| d.id == id) {
                    d.holds = kinds.trim().into();
                }
            }
            _ => {}
        }
    }
    Ok(m)
}

/// Said beside what the installer found about firmware
pub const FIRMWARE: &str = "update firmware before installing, by hand: an update \
afterwards can change the boot measurements the disk key is tied to, and the key would have to be typed";

/// Nothing a machine says tells whether it starts again by itself after a
/// power cut: only its firmware settings do
pub const POWER: &str = "set the firmware to power on after a power cut: this cannot be \
read from here, so check it by hand";

pub const OLD_BANK: &str = "its TPM keeps no SHA-256 boot measurements, and the firmware \
did not turn them on: this box would use the older SHA-1 ones";

impl Machine {
    /// The boot measurements its disk key gets tied to: SHA-256, and SHA-1
    /// only for a machine that has nothing better
    pub fn pcr_bank(&self) -> Option<&'static str> {
        ["sha256", "sha1"]
            .into_iter()
            .find(|b| self.pcr_banks.contains(*b))
    }

    /// Why this machine cannot be a box, one reason each. `small` lets a test
    /// machine be under the sizes; nothing lets it be without the security.
    pub fn problems(&self, small: bool) -> Vec<String> {
        let mut out = Vec::new();
        if !matches!(self.arch.as_str(), "x86_64" | "aarch64") {
            out.push(format!(
                "the processor is {}, not x86_64 or aarch64",
                self.arch
            ));
        }
        if !self.uefi {
            out.push("it did not boot with UEFI".into());
        }
        if !self.tpm2 {
            out.push("there is no TPM 2.0 (turn it on in the firmware settings)".into());
        }
        if self.tpm2 && self.pcr_bank().is_none() {
            out.push("the TPM keeps no boot measurements".into());
        }
        if !self.setup_mode {
            out.push(
                "Secure Boot is not in setup mode (clear its keys in the firmware settings)".into(),
            );
        }
        if self.wired.is_empty() {
            out.push("there is no wired network card".into());
        }
        if !small && self.threads < MIN_THREADS {
            out.push(format!(
                "it has {} threads, of {MIN_THREADS} needed",
                self.threads
            ));
        }
        if !small && self.memory < MIN_MEMORY {
            out.push(format!(
                "it has {} GB of memory, of 8 needed",
                self.memory / 1_000_000_000
            ));
        }
        out
    }

    /// The disk the system goes on, where there is no choosing to do
    pub fn only_system_disk(&self, small: bool) -> Result<String> {
        let could: Vec<&Disk> = self
            .disks
            .iter()
            .filter(|d| !d.in_use && !d.id.contains("/usb-"))
            .filter(|d| small || d.bytes >= MIN_SYSTEM_DISK)
            .collect();
        match could.as_slice() {
            [one] => Ok(one.id.clone()),
            [] => anyhow::bail!("nothing was erased: no disk here can hold the system"),
            _ => anyhow::bail!(
                "nothing was erased: say which disk with --system-disk (and --data-disk): {}",
                could
                    .iter()
                    .map(|d| d.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// Why these disks cannot be used as asked
    pub fn disk_problems(&self, system: &[String], data: &[String], small: bool) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for (id, is_system) in system
            .iter()
            .map(|d| (d, true))
            .chain(data.iter().map(|d| (d, false)))
        {
            if !seen.insert(id) {
                out.push(format!("{id} is named twice"));
                continue;
            }
            match self.disks.iter().find(|d| &d.id == id) {
                None => out.push(format!("there is no disk {id}")),
                Some(d) if d.in_use => {
                    out.push(format!("{id} is in use, by the installer perhaps"))
                }
                Some(d) if is_system && !small && d.bytes < MIN_SYSTEM_DISK => {
                    out.push(format!("{id} is under 128 GB, too small for the system"))
                }
                Some(_) => {}
            }
        }
        out
    }

    pub fn report(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{}, {} threads, {} GB of memory, wired: {}",
            self.arch,
            self.threads,
            self.memory / 1_000_000_000,
            self.wired.join(" ")
        );
        for d in &self.disks {
            let note = if d.in_use { "  (in use)" } else { "" };
            let _ = writeln!(
                out,
                "disk {}  {} GB  {}{note}",
                d.id,
                d.bytes / 1_000_000_000,
                d.model
            );
        }
        if self.pcr_bank() == Some("sha1") {
            let _ = writeln!(out, "note: {OLD_BANK}");
        }
        match &self.firmware {
            Some(found) if found.contains("newer firmware is published") => {
                let _ = writeln!(out, "firmware {found}\nnote: {FIRMWARE}");
            }
            Some(found) => {
                let _ = writeln!(out, "firmware {found}");
            }
            None => {
                let _ = writeln!(
                    out,
                    "firmware: the installer has not looked for newer firmware"
                );
            }
        }
        let _ = writeln!(out, "note: {POWER}");
        let problems = self.problems(false);
        if problems.is_empty() {
            out.push_str("it can be a box\n");
        }
        for p in problems {
            let _ = writeln!(out, "cannot be a box: {p}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "arch x86_64\nuefi 1\nsetup-mode 1\ntpm 2\npcr sha256\npcr sha1\nthreads 8\nmemory 16000000000\n\
wired enp1s0\nmodule nvme\nmodule nvme\nmodule r8169\n\
disk /dev/disk/by-id/nvme-A 512000000000 0 Fast Disk\n\
disk /dev/disk/by-id/usb-B 32000000000 1 Stick\n";

    #[test]
    fn a_driver_built_into_the_kernel_names_no_module() {
        let script = include_str!("probe.sh");
        let start = script.find("driver() {").unwrap();
        let end = start + script[start..].find("\n}\n").unwrap() + 3;
        let dir = std::env::temp_dir().join(format!("commonty-probe-{}", std::process::id()));
        // a built-in driver with no module link, one with a link (pcieportdrv)
        // but no initstate, and one whose driver is a loaded module
        for d in ["built-in/driver", "linked/driver", "loaded/driver", "pcieportdrv"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::fs::create_dir_all(dir.join("r8152/initstate")).unwrap();
        for (dev, module) in [("linked", "pcieportdrv"), ("loaded", "r8152")] {
            let link = dir.join(dev).join("driver/module");
            if !link.exists() {
                std::os::unix::fs::symlink(dir.join(module), link).unwrap();
            }
        }
        let ask = format!(
            "set -eu\n{}driver \"$1/built-in\"\ndriver \"$1/linked\"\ndriver \"$1/loaded\"",
            &script[start..end]
        );
        let out = std::process::Command::new("sh")
            .args(["-c", &ask, "sh"])
            .arg(&dir)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap(), "r8152\n");
    }

    #[test]
    fn sha1_is_used_only_where_there_is_nothing_better_and_is_said() {
        let good = parse(GOOD).unwrap();
        assert_eq!(good.pcr_bank(), Some("sha256"));
        assert!(!good.report().contains("SHA-1"));
        let old = parse(&GOOD.replace("pcr sha256\n", "")).unwrap();
        assert_eq!(old.pcr_bank(), Some("sha1"));
        assert!(old.problems(false).is_empty());
        assert!(old.report().contains("SHA-1"));
        let none = parse(&GOOD.replace("pcr sha256\npcr sha1\n", "")).unwrap();
        assert_eq!(none.problems(false).len(), 1);
    }

    #[test]
    fn the_system_disk_is_taken_only_where_there_is_no_choice() {
        let m = parse(&format!(
            "{GOOD}holds /dev/disk/by-id/nvme-A vfat zfs_member \n"
        ))
        .unwrap();
        assert_eq!(m.disks[0].holds, "vfat zfs_member");
        assert_eq!(m.only_system_disk(false).unwrap(), "/dev/disk/by-id/nvme-A");
        let two = format!("{GOOD}disk /dev/disk/by-id/ata-C 512000000000 0 Other\n");
        assert!(parse(&two).unwrap().only_system_disk(false).is_err());
        assert!(parse("arch x86_64\n")
            .unwrap()
            .only_system_disk(false)
            .is_err());
    }

    #[test]
    fn firmware_is_said_with_what_to_do_and_power_is_left_to_a_person() {
        let m = parse(&format!(
            "{GOOD}firmware V1.07: newer firmware is published: System Firmware: 1.14\n"
        ))
        .unwrap();
        let report = m.report();
        assert!(
            report.contains("firmware V1.07: newer firmware"),
            "{report}"
        );
        assert!(
            report.contains(FIRMWARE) && report.contains(POWER),
            "{report}"
        );
        let quiet = parse(GOOD).unwrap().report();
        assert!(
            quiet.contains("has not looked") && !quiet.contains(FIRMWARE),
            "{quiet}"
        );
    }

    #[test]
    fn a_good_machine_has_no_problems() {
        let m = parse(GOOD).unwrap();
        assert!(m.problems(false).is_empty(), "{:?}", m.problems(false));
        assert_eq!(m.modules.len(), 2);
        assert_eq!(m.disks[0].model, "Fast Disk");
    }

    #[test]
    fn each_lack_is_named_and_small_forgives_only_size() {
        let m = parse("arch riscv64\nsetup-mode 0\ntpm \nthreads 2\nmemory 2000000000\n").unwrap();
        assert_eq!(m.problems(false).len(), 7);
        assert_eq!(m.problems(true).len(), 5);
    }

    #[test]
    fn disks_must_exist_be_free_and_be_named_once() {
        let m = parse(GOOD).unwrap();
        let a = "/dev/disk/by-id/nvme-A".to_string();
        let b = "/dev/disk/by-id/usb-B".to_string();
        assert!(m
            .disk_problems(std::slice::from_ref(&a), &[], false)
            .is_empty());
        assert_eq!(
            m.disk_problems(std::slice::from_ref(&a), std::slice::from_ref(&a), false)
                .len(),
            1
        );
        assert_eq!(m.disk_problems(&[b], &["/dev/nope".into()], false).len(), 2);
    }
}

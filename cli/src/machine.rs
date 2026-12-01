use crate::ssh::Target;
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
}

#[derive(Debug, Default)]
pub struct Machine {
    pub arch: String,
    pub uefi: bool,
    pub setup_mode: bool,
    pub tpm2: bool,
    pub threads: u64,
    pub memory: u64,
    pub wired: Vec<String>,
    pub modules: BTreeSet<String>,
    pub disks: Vec<Disk>,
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
            "threads" => m.threads = value.parse().context("threads")?,
            "memory" => m.memory = value.parse().context("memory")?,
            "wired" => m.wired.push(value.into()),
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
                });
            }
            _ => {}
        }
    }
    Ok(m)
}

impl Machine {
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

    const GOOD: &str = "arch x86_64\nuefi 1\nsetup-mode 1\ntpm 2\nthreads 8\nmemory 16000000000\n\
wired enp1s0\nmodule nvme\nmodule nvme\nmodule r8169\n\
disk /dev/disk/by-id/nvme-A 512000000000 0 Fast Disk\n\
disk /dev/disk/by-id/usb-B 32000000000 1 Stick\n";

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

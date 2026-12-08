// What a remote computer is, as its owner saved it, checked before anything
// is made from it.

use commonty_compute_core::placement::Choice;
use serde::{Deserialize, Serialize};

pub const GIB: u64 = 1 << 30;
pub const MIN_MEMORY: u64 = GIB / 2;
pub const MIN_ROOT: u64 = 8 * GIB;
pub const MIN_HOME: u64 = GIB;
// the QEMU process's own memory beside the guest's, counted at admission
pub const OVERHEAD: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Ubuntu,
    Debian,
    Fedora,
    Nixos,
}

impl Os {
    pub fn label(self) -> &'static str {
        match self {
            Os::Ubuntu => "ubuntu",
            Os::Debian => "debian",
            Os::Fedora => "fedora",
            Os::Nixos => "nixos",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Where {
    Any,
    MyHardwareOnly,
}

impl Where {
    pub fn choice(self) -> Choice {
        match self {
            Where::Any => Choice::Any,
            Where::MyHardwareOnly => Choice::MineOnly,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Computer {
    /// 16 lowercase hex digits, made by the owner's app
    pub id: String,
    /// the owner's name for it, shown in the app only
    pub name: String,
    pub os: Os,
    pub cpu_millis: u64,
    pub memory: u64,
    pub root_bytes: u64,
    pub home_bytes: u64,
    #[serde(rename = "where")]
    pub place: Where,
    /// nested virtualisation: placed only on boxes that offer it
    #[serde(default)]
    pub nested: bool,
}

impl Computer {
    pub fn check(&self) -> Result<(), String> {
        if self.id.len() != 16 || !self.id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err("a computer's id is 16 lowercase hex digits".into());
        }
        if self.name.is_empty() || self.name.chars().count() > 64 || self.name.chars().any(char::is_control) {
            return Err("a name of 1 to 64 characters".into());
        }
        if self.cpu_millis < 250 || self.cpu_millis % 250 != 0 || self.cpu_millis > 64_000 {
            return Err("cores in quarters, from a quarter to 64".into());
        }
        if self.memory < MIN_MEMORY || self.memory % (1 << 20) != 0 || self.memory > 512 * GIB {
            return Err("memory in whole MiB, from 512 MiB".into());
        }
        if self.root_bytes < MIN_ROOT || self.root_bytes % GIB != 0 || self.root_bytes > 16384 * GIB {
            return Err("a system disk in whole GiB, from 8 GiB".into());
        }
        if self.home_bytes < MIN_HOME || self.home_bytes % GIB != 0 || self.home_bytes > 16384 * GIB {
            return Err("a home disk in whole GiB, from 1 GiB".into());
        }
        Ok(())
    }

    /// The new settings, if they may replace these: a disk only grows, and
    /// the id and the OS stay (a new OS is a rebuild)
    pub fn resize(&self, to: &Computer) -> Result<(), String> {
        to.check()?;
        if to.id != self.id || to.os != self.os {
            return Err("a resize keeps the computer and its OS: rebuild to change the OS".into());
        }
        if to.root_bytes < self.root_bytes || to.home_bytes < self.home_bytes {
            return Err("a disk only grows".into());
        }
        Ok(())
    }

    /// what the box must have free for it: the VM's cores, and its memory
    /// with QEMU's own
    pub fn needs(&self) -> commonty_compute_core::placement::Res {
        commonty_compute_core::placement::Res {
            cpu_millis: self.cpu_millis,
            memory: self.memory + OVERHEAD,
        }
    }

    pub fn tap(&self) -> String {
        // IFNAMSIZ is 16 with its NUL: "vm-" and 12 of the id's digits
        format!("vm-{}", &self.id[..12])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> Computer {
        Computer {
            id: "0123456789abcdef".into(),
            name: "dev box".into(),
            os: Os::Ubuntu,
            cpu_millis: 2000,
            memory: 4 * GIB,
            root_bytes: 32 * GIB,
            home_bytes: 16 * GIB,
            place: Where::Any,
            nested: false,
        }
    }

    #[test]
    fn checked() {
        sample().check().unwrap();
        for bad in [
            Computer { id: "0123".into(), ..sample() },
            Computer { id: "0123456789ABCDEF".into(), ..sample() },
            Computer { name: "".into(), ..sample() },
            Computer { name: "a\nb".into(), ..sample() },
            Computer { cpu_millis: 100, ..sample() },
            Computer { cpu_millis: 1100, ..sample() },
            Computer { memory: 1 << 20, ..sample() },
            Computer { root_bytes: GIB, ..sample() },
            Computer { home_bytes: GIB + 1, ..sample() },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn disks_only_grow() {
        let c = sample();
        assert!(c.resize(&Computer { root_bytes: 64 * GIB, cpu_millis: 4000, ..sample() }).is_ok());
        assert!(c.resize(&Computer { home_bytes: 8 * GIB, ..sample() }).is_err());
        assert!(c.resize(&Computer { os: Os::Fedora, ..sample() }).is_err());
    }

    #[test]
    fn a_tap_name_fits_linux() {
        assert!(sample().tap().len() < 16);
        assert!(sample().tap().starts_with("vm-"), "the firewall matches vm-*");
    }

    #[test]
    fn the_saved_form() {
        let j = serde_json::to_value(sample()).unwrap();
        assert_eq!(j["where"], "any");
        assert_eq!(j["os"], "ubuntu");
        let mut extra = j.clone();
        extra["command"] = "rm -rf /".into();
        assert!(serde_json::from_value::<Computer>(extra).is_err(), "nothing unknown is taken");
    }
}

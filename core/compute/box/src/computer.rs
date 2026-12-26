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
// private networks a computer is on at once, one NIC each
pub const MAX_NETWORKS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Ubuntu,
    Debian,
    Fedora,
    Nixos,
    /// a game server: one image for every game, its runner reached over
    /// the game channel (games.rs)
    Games,
}

impl Os {
    pub fn label(self) -> &'static str {
        match self {
            Os::Ubuntu => "ubuntu",
            Os::Debian => "debian",
            Os::Fedora => "fedora",
            Os::Nixos => "nixos",
            Os::Games => "games",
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
    /// the private networks it is on, one NIC each (a game server: its
    /// owner's and its players'), as the controller placed it
    #[serde(default)]
    pub networks: Vec<Nic>,
}

/// A computer's place on a private network (commonty_network::vm)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nic {
    /// the network's id, 64 lowercase hex digits
    pub network: String,
    /// its node there, `name.owner`
    pub node: String,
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
        if self.networks.len() > MAX_NETWORKS {
            return Err(format!("at most {MAX_NETWORKS} private networks"));
        }
        for (i, n) in self.networks.iter().enumerate() {
            if n.network.len() != 64 || !n.network.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                return Err("a network's id is 64 lowercase hex digits".into());
            }
            let label = |l: &str| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if n.node.len() > 253 || n.node.split('.').count() < 2 || !n.node.split('.').all(label) {
                return Err("a node is name.owner, in lowercase labels".into());
            }
            if self.networks[..i].iter().any(|m| m.network == n.network) {
                return Err("one NIC per network".into());
            }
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
        if !self.same_owner(&to.networks) {
            return Err("a resize keeps the computer's networks and its owner's name".into());
        }
        Ok(())
    }

    /// The same networks, and on each the same owner's name behind its own:
    /// whose a computer is never changes. A game server, which lets nobody
    /// in, follows its owner to a new username
    fn same_owner(&self, to: &[Nic]) -> bool {
        let of = |nics: &[Nic]| -> Vec<(String, String)> {
            let owner = |n: &Nic| if self.os == Os::Games { "" } else { n.node.rsplit('.').next().unwrap_or("") }.to_string();
            nics.iter().map(|n| (n.network.clone(), owner(n))).collect()
        };
        of(to) == of(&self.networks)
    }

    /// The settings under another name, on the same networks
    pub fn renamed(&self, name: &str, networks: &[Nic]) -> Result<Computer, String> {
        let to = Computer { name: name.into(), networks: networks.to_vec(), ..self.clone() };
        to.check()?;
        if !self.same_owner(networks) {
            return Err("a new name keeps the computer's networks and its owner's name".into());
        }
        Ok(to)
    }

    /// what the box must have free for it: the VM's cores, and its memory
    /// with QEMU's own
    pub fn needs(&self) -> commonty_compute_core::placement::Res {
        commonty_compute_core::placement::Res {
            cpu_millis: self.cpu_millis,
            memory: self.memory + OVERHEAD,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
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
            networks: vec![],
        }
    }

    #[test]
    fn networks_checked() {
        let nic = |network: &str, node: &str| Nic { network: network.into(), node: node.into() };
        let id = "ab".repeat(32);
        Computer { networks: vec![nic(&id, "dev.dana"), nic(&"cd".repeat(32), "craft.dana")], ..sample() }.check().unwrap();
        for bad in [
            vec![nic("ab", "dev.dana")],
            vec![nic(&"AB".repeat(32), "dev.dana")],
            vec![nic(&id, "dev")],
            vec![nic(&id, "Dev.dana")],
            vec![nic(&id, "dev..dana")],
            vec![nic(&id, "dev.dana\n")],
            vec![nic(&id, "dev.dana"), nic(&id, "other.dana")],
            (0..5).map(|i| nic(&format!("{i:064x}"), "dev.dana")).collect(),
        ] {
            assert!(Computer { networks: bad.clone(), ..sample() }.check().is_err(), "{bad:?}");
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
    fn the_saved_form() {
        let j = serde_json::to_value(sample()).unwrap();
        assert_eq!(j["where"], "any");
        assert_eq!(j["os"], "ubuntu");
        let mut extra = j.clone();
        extra["command"] = "rm -rf /".into();
        assert!(serde_json::from_value::<Computer>(extra).is_err(), "nothing unknown is taken");
    }
}

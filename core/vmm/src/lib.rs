//! The VM engines Commonty runs guests on (docs/design/ci.md and
//! docs/design/compute.md, VM engines): QEMU and Cloud Hypervisor. CI jobs
//! and remote computers both choose one here, and every Cloud Hypervisor
//! command line is built here, so the rules it keeps (no console, no
//! display, seccomp and Landlock on, only the devices asked for) hold for
//! both.
use serde::{Deserialize, Serialize};
use std::path::Path;

pub mod api;
pub mod ch;
pub mod passt;

/// A VM engine
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    Qemu,
    CloudHypervisor,
}

impl Engine {
    pub fn label(self) -> &'static str {
        match self {
            Engine::Qemu => "qemu",
            Engine::CloudHypervisor => "cloud-hypervisor",
        }
    }
}

/// Which engine a box runs each kind of guest on. Linux guests on Cloud
/// Hypervisor, Windows guests on QEMU until Windows passes its VM tests on
/// Cloud Hypervisor on Intel and AMD (David's decision, 2026-12-22)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Engines {
    #[serde(default = "linux_default")]
    pub linux: Engine,
    #[serde(default = "windows_default")]
    pub windows: Engine,
}

fn linux_default() -> Engine {
    Engine::CloudHypervisor
}
fn windows_default() -> Engine {
    Engine::Qemu
}

impl Default for Engines {
    fn default() -> Self {
        Engines { linux: linux_default(), windows: windows_default() }
    }
}

impl Engines {
    /// The engine one guest runs on: the box's choice for its OS, when its
    /// image can boot there and the box has that engine; QEMU otherwise
    /// (every image boots on QEMU)
    pub fn pick(&self, windows: bool, image: &[Engine], installed: &[Engine]) -> Engine {
        let wanted = if windows { self.windows } else { self.linux };
        if (wanted == Engine::Qemu || image.contains(&wanted)) && installed.contains(&wanted) {
            wanted
        } else {
            Engine::Qemu
        }
    }
}

/// The engines an image boots on when its catalog names none: QEMU, the one
/// every image was made for before Cloud Hypervisor came
pub fn qemu_only() -> Vec<Engine> {
    vec![Engine::Qemu]
}

/// A path an engine's option grammar cannot misread: absolute, UTF-8, and
/// without the separators of either engine's options
pub fn safe(path: &Path) -> Result<&str, String> {
    let text = path.to_str().ok_or("a path that is not UTF-8")?;
    if !path.is_absolute() || text.contains([',', '=', '\n', '\0', '\r', '"', ' ']) {
        return Err(format!("a path a VM engine could misread: {text}"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_on_cloud_hypervisor_windows_on_qemu() {
        let both = [Engine::Qemu, Engine::CloudHypervisor];
        let e = Engines::default();
        assert_eq!(e.pick(false, &both, &both), Engine::CloudHypervisor);
        assert_eq!(e.pick(true, &both, &both), Engine::Qemu);
        // an image made before Cloud Hypervisor, or a box without it
        assert_eq!(e.pick(false, &qemu_only(), &both), Engine::Qemu);
        assert_eq!(e.pick(false, &both, &[Engine::Qemu]), Engine::Qemu);
        // a box set to QEMU for Linux; Windows on Cloud Hypervisor only by choice
        let q = Engines { linux: Engine::Qemu, windows: Engine::CloudHypervisor };
        assert_eq!(q.pick(false, &both, &both), Engine::Qemu);
        assert_eq!(q.pick(true, &both, &both), Engine::CloudHypervisor);
        let e: Engines = serde_json::from_str("{}").unwrap();
        assert_eq!(e, Engines::default());
        assert_eq!(serde_json::to_string(&Engine::CloudHypervisor).unwrap(), "\"cloud-hypervisor\"");
    }

    #[test]
    fn odd_paths_are_refused() {
        for p in ["relative", "/a,b", "/a=b", "/a\nb", "/a b", "/a\"b"] {
            assert!(safe(Path::new(p)).is_err(), "{p}");
        }
        assert_eq!(safe(Path::new("/run/commonty-ci/x/disk.qcow2")).unwrap(), "/run/commonty-ci/x/disk.qcow2");
    }
}

//! Fixed installed QEMU adapter. All workflow execution occurs in the guest;
//! the controller never provides a host executable, mount, device or argument.
use commonty_ci_client::{Architecture, Input, Network, Os};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub path: PathBuf,
    pub os: Os,
    pub architecture: Architecture,
    pub firmware: Option<PathBuf>,
    pub virtual_size: u64,
    /// the label it answers for, when the box made it ready (adapter.rs)
    #[serde(default)]
    pub name: Option<String>,
    /// a newer image answers for the label now; this one only for its hash
    #[serde(default)]
    pub previous: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installed {
    pub qemu: PathBuf,
    pub qemu_img: PathBuf,
    pub images: BTreeMap<String, Image>,
    pub host_os: Os,
    pub host_architecture: Architecture,
    pub apple_hardware: bool,
    pub maximum_cpu_millis: u64,
    pub maximum_memory_bytes: u64,
    pub maximum_scratch_bytes: u64,
    /// what a Windows guest boots with: UEFI with Secure Boot and a TPM, as
    /// Windows 11 requires (none: the box runs no Windows)
    #[serde(default)]
    pub windows: Option<WindowsFirmware>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowsFirmware {
    /// OVMF's code, built with Secure Boot
    pub code: PathBuf,
    /// its variables with Microsoft's keys enrolled: copied for each job
    pub vars: PathBuf,
    pub swtpm: PathBuf,
}

/// What a Windows guest's QEMU, swtpm and page cache take of the job's
/// memory, beyond the guest's own RAM
pub const WINDOWS_OVERHEAD_MIB: u64 = 768;

/// A Windows guest's CPU: no VMX or SVM, so Windows starts no hypervisor of
/// its own for VBS (one more level of virtualization, which crawled on
/// GitHub's AMD runners), and Hyper-V's enlightenments, so its timers,
/// interrupts and TLB flushes take far fewer exits. Also images/windows/build.sh
pub const WINDOWS_CPU: &str = "host,-vmx,-svm,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-time,hv-synic,hv-stimer,hv-frequencies,hv-tlbflush,hv-ipi";

/// The disks a Windows guest is given instead of fw_cfg and virtio-serial,
/// which Windows has no driver for: each starts with a 512-byte sector
/// naming it, so the guest finds them among its disks
pub const WINDOWS_REQUEST: &[u8; 8] = b"CMTCIRQ1";
pub const WINDOWS_SOURCE: &[u8; 8] = b"CMTCISR1";
pub const WINDOWS_OUTPUT: &[u8; 8] = b"CMTCIOU1";
pub const SECTOR: u64 = 512;

impl Installed {
    /// The image the job runs on and its SHA-256: the one named by hash, or
    /// the label's current one
    pub fn image(&self, input: &Input) -> Result<(&String, &Image), String> {
        input.validate()?;
        let wanted = &input.target.image;
        let (hash, _) = if commonty_ci_client::image_label(wanted) {
            self.images
                .iter()
                .find(|(_, i)| i.name.as_deref() == Some(wanted.as_str()) && !i.previous)
        } else {
            self.images.get_key_value(wanted)
        }
        .ok_or("requested guest image is not installed")?;
        Ok((hash, self.chosen(input, hash)?))
    }

    /// The image already chosen for the job, by its hash: still installed,
    /// still the job's (its pinned hash, or one answering for its label,
    /// current or previous), still fitting this host and the job's budget
    pub fn chosen(&self, input: &Input, hash: &str) -> Result<&Image, String> {
        input.validate()?;
        let image = self.images.get(hash).ok_or("the chosen guest image is not installed")?;
        let wanted = &input.target.image;
        let theirs = if commonty_ci_client::image_label(wanted) {
            image.name.as_deref() == Some(wanted.as_str())
        } else {
            wanted == hash
        };
        if !theirs {
            return Err("the chosen guest image is not the job's".into());
        }
        if image.os != input.target.os
            || image.architecture != input.target.architecture
            || image.architecture != self.host_architecture
            || (image.os == Os::MacOs && (!self.apple_hardware || self.host_os != Os::MacOs))
            || input.requirements.cpu_millis > self.maximum_cpu_millis
            || input.requirements.memory_bytes > self.maximum_memory_bytes
            || input.requirements.scratch_bytes > self.maximum_scratch_bytes
            || input.requirements.scratch_bytes == 0
        {
            return Err("incompatible CI image, hardware or resource budget".into());
        }
        Ok(image)
    }

    pub fn create_disk(
        &self,
        input: &Input,
        image: &str,
        disk: &Path,
        key: &Path,
        virtual_size: u64,
    ) -> Result<Command, String> {
        let image = self.chosen(input, image)?;
        // a thin overlay on the shared image: its size is only what the
        // guest sees, never reserved; what the job writes is capped while
        // it runs (host.rs, Watch)
        let virtual_size = virtual_size.max(image.virtual_size);
        // Paths below are generated by the local adapter or installed release.
        // QEMU's comma-separated option grammar must not reinterpret a path.
        for path in [&image.path, disk, key] {
            safe_option_path(path)?;
        }
        let mut command = Command::new(&self.qemu_img);
        command
            .env_clear()
            .args(["create", "--object"])
            .arg(format!("secret,id=jobkey,file={}", key.display()))
            .args(["-f", "qcow2", "-b"])
            .arg(&image.path)
            .args(["-F", "qcow2", "-o"])
            .arg("encrypt.format=luks,encrypt.key-secret=jobkey")
            .arg(disk)
            .arg(virtual_size.to_string());
        Ok(command)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn launch(
        &self,
        input: &Input,
        image: &str,
        disk: &Path,
        key: &Path,
        request: &Path,
        source: &Path,
        output: &Path,
    ) -> Result<Command, String> {
        let image = self.chosen(input, image)?;
        for path in [disk, key, request, source, output] {
            safe_option_path(path)?;
        }
        let mut command = Command::new(&self.qemu);
        command.env_clear().args([
            "-no-user-config",
            "-nodefaults",
            "-display",
            "none",
            "-monitor",
            "none",
            "-no-reboot",
        ]);
        let accelerator = match self.host_os {
            Os::Linux => "kvm",
            Os::MacOs => "hvf",
            Os::Windows => "whpx",
        };
        command
            .args(["-accel", accelerator, "-smp"])
            .arg(input.requirements.cpu_millis.div_ceil(1000).to_string())
            // Admission includes a fixed256MiB host/QEMU overhead. The whole
            // VM scope is also capped to the admitted total by the launcher.
            .arg("-m")
            .arg(format!(
                "{}M",
                input.requirements.memory_bytes / (1024 * 1024) - 256
            ))
            .args(["-object"])
            .arg(format!("secret,id=jobkey,file={}", key.display()))
            .args(["-drive"])
            .arg(format!(
                "file={},format=qcow2,encrypt.key-secret=jobkey,if=virtio",
                disk.display()
            ))
            .args(["-fw_cfg"])
            .arg(format!(
                "name=opt/commonty/ci-request,file={}",
                request.display()
            ))
            .args(["-drive"])
            .arg(format!(
                "file={},format=raw,if=virtio,readonly=on",
                source.display()
            ))
            // The supervisor bounds the result metadata read from this socket;
            // a hostile guest cannot fill the host filesystem with serial data.
            .args(["-chardev"])
            .arg(format!(
                "socket,id=ciresult,path={},server=on,wait=off",
                output.display()
            ))
            .args([
                "-device",
                "virtio-serial",
                "-device",
                "virtserialport,chardev=ciresult,name=org.commonty.ci.result",
            ]);
        if let Some(firmware) = &image.firmware {
            safe_option_path(firmware)?;
            command.arg("-bios").arg(firmware);
        }
        // User-mode NAT exposes no inbound forwarded port. The dedicated
        // service's firewall additionally rejects host/LAN/link-local ranges.
        match input.network {
            Network::None => {
                command.args(["-nic", "none"]);
            }
            Network::Outbound => {
                command.args(["-nic", "user,model=virtio-net-pci,restrict=off,ipv6=off"]);
            }
        }
        Ok(command)
    }
}

impl Installed {
    /// A Windows guest's machine: q35 with SMM and Secure Boot firmware, a
    /// TPM (swtpm, `tpm` its socket), AHCI disks and an e1000e NIC, all with
    /// drivers in Windows itself. The request and result travel on raw
    /// disks (`request`, `output`) where Linux guests use fw_cfg and a
    /// virtio-serial port.
    #[allow(clippy::too_many_arguments)]
    pub fn launch_windows(
        &self,
        input: &Input,
        image: &str,
        disk: &Path,
        key: &Path,
        request: &Path,
        source: &Path,
        output: &Path,
        vars: &Path,
        tpm: &Path,
    ) -> Result<Command, String> {
        let chosen = self.chosen(input, image)?;
        if chosen.os != Os::Windows {
            return Err("not a Windows image".into());
        }
        let firmware = self.windows.as_ref().ok_or("this box runs no Windows guests")?;
        if input.requirements.memory_bytes / (1024 * 1024) <= WINDOWS_OVERHEAD_MIB + 1024 {
            return Err("a Windows job needs more than 1.75 GiB of memory".into());
        }
        for path in [disk, key, request, source, output, vars, tpm, &firmware.code] {
            safe_option_path(path)?;
        }
        let mut command = Command::new(&self.qemu);
        command.env_clear().args([
            "-no-user-config", "-nodefaults", "-display", "none", "-monitor", "none", "-no-reboot",
            "-machine", "q35,smm=on,accel=kvm", "-cpu", WINDOWS_CPU,
            "-global", "driver=cfi.pflash01,property=secure,value=on",
            "-smp",
        ]);
        command
            .arg(input.requirements.cpu_millis.div_ceil(1000).to_string())
            .arg("-m")
            // the attempt unit's MemoryMax is the job's whole memory: Windows'
            // QEMU (UEFI, a TPM, NVMe queues, the encrypted disk) takes more
            // of it than a Linux guest's 256 MiB, and with only that left the
            // unit sat at its limit and Windows crawled (ci-vm-windows: 5 min
            // of CPU in the job's 30, never done; with 768 MiB, done in 2)
            .arg(format!("{}M", input.requirements.memory_bytes / (1024 * 1024) - WINDOWS_OVERHEAD_MIB))
            .arg("-drive")
            .arg(format!("if=pflash,format=raw,unit=0,readonly=on,file={}", firmware.code.display()))
            .arg("-drive")
            .arg(format!("if=pflash,format=raw,unit=1,file={}", vars.display()))
            .arg("-chardev")
            .arg(format!("socket,id=tpm,path={}", tpm.display()))
            .args(["-tpmdev", "emulator,id=tpm0,chardev=tpm", "-device", "tpm-crb,tpmdev=tpm0"])
            .arg("-object")
            .arg(format!("secret,id=jobkey,file={}", key.display()))
            // NVMe, with Windows' own driver: QEMU's AHCI crashes
            // (ahci_commit_buf) when a slow guest resets its port mid-transfer
            .arg("-drive")
            .arg(format!("if=none,id=root,file={},format=qcow2,encrypt.key-secret=jobkey", disk.display()))
            .args(["-device", "nvme,serial=root,drive=root,bootindex=0"])
            .arg("-drive")
            // the attempt's own copies, never read back by the host
            .arg(format!("if=none,id=request,file={},format=raw", request.display()))
            .args(["-device", "nvme,serial=request,drive=request"])
            .arg("-drive")
            .arg(format!("if=none,id=source,file={},format=raw", source.display()))
            .args(["-device", "nvme,serial=source,drive=source"])
            .arg("-drive")
            .arg(format!("if=none,id=output,file={},format=raw", output.display()))
            .args(["-device", "nvme,serial=output,drive=output"]);
        match input.network {
            Network::None => {
                command.args(["-nic", "none"]);
            }
            Network::Outbound => {
                command.args(["-nic", "user,model=e1000e,restrict=off,ipv6=off"]);
            }
        }
        Ok(command)
    }
}

fn safe_option_path(path: &Path) -> Result<(), String> {
    let text = path.to_str().ok_or("non-UTF8 QEMU path")?;
    if !path.is_absolute() || text.contains([',', '\n', '\0', '\r']) {
        Err("unsafe QEMU option path".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a production launch never writes the job's console anywhere: a file
    // console would be plaintext, persistent and uncapped
    #[test]
    fn launch_has_no_console() {
        let input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
            "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
            "workflow_digest": "d".repeat(64), "job_name": "test",
            "engine_revision": commonty_ci_client::ENGINE_REV,
            "target": {"os": "Linux", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
            "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
            "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main",
            "secrets": []
        }))
        .unwrap();
        let installed = Installed {
            qemu: "/qemu".into(),
            qemu_img: "/qemu-img".into(),
            images: BTreeMap::from([(
                "e".repeat(64),
                Image {
                    path: "/image.qcow2".into(),
                    os: Os::Linux,
                    architecture: Architecture::X86_64,
                    firmware: None,
                    virtual_size: 1 << 20,
                    name: None,
                    previous: false,
                },
            )]),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30,
            windows: None,
        };
        let p = |s: &str| PathBuf::from(format!("/run/commonty-ci-x/{s}"));
        let command = installed
            .launch(&input, &"e".repeat(64), &p("disk"), &p("key"), &p("request"), &p("source"), &p("output"))
            .unwrap();
        let args: Vec<String> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(!args.iter().any(|a| a == "-serial" || a.starts_with("file:")), "{args:?}");
        assert!(args.windows(2).any(|w| w[0] == "-nodefaults"));
    }

    // a Windows job's machine likewise: no monitor (a socket into a guest's
    // memory) and no display, so no diagnostic run's build reaches a box
    #[test]
    fn a_windows_launch_has_no_monitor_or_display() {
        let input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
            "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
            "workflow_digest": "d".repeat(64), "job_name": "test",
            "engine_revision": commonty_ci_client::ENGINE_REV,
            "target": {"os": "Windows", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": ["77".repeat(32)]},
            "requirements": {"cpu_millis": 2000, "memory_bytes": 3758096384u64, "scratch_bytes": 1073741824, "named": []},
            "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
            "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main",
            "secrets": []
        }))
        .unwrap();
        let installed = Installed {
            qemu: "/qemu".into(),
            qemu_img: "/qemu-img".into(),
            images: BTreeMap::from([(
                "e".repeat(64),
                Image {
                    path: "/image.qcow2".into(),
                    os: Os::Windows,
                    architecture: Architecture::X86_64,
                    firmware: None,
                    virtual_size: 1 << 20,
                    name: None,
                    previous: false,
                },
            )]),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false,
            maximum_cpu_millis: 2000,
            maximum_memory_bytes: 4 << 30,
            maximum_scratch_bytes: 1 << 30,
            windows: Some(WindowsFirmware { code: "/ovmf/code.fd".into(), vars: "/ovmf/vars.fd".into(), swtpm: "/swtpm".into() }),
        };
        let p = |s: &str| PathBuf::from(format!("/run/commonty-ci-x/{s}"));
        let command = installed
            .launch_windows(&input, &"e".repeat(64), &p("disk"), &p("key"), &p("request"), &p("source"), &p("output"), &p("vars.fd"), &p("tpm"))
            .unwrap();
        let args: Vec<String> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let monitors: Vec<&str> = args.windows(2).filter(|w| w[0] == "-monitor").map(|w| w[1].as_str()).collect();
        assert_eq!(monitors, vec!["none"], "{args:?}");
        assert!(args.windows(2).any(|w| w[0] == "-display" && w[1] == "none"), "{args:?}");
        assert!(!args.iter().any(|a| a.contains("VGA") || a.contains("qxl") || a.contains("vnc") || a.contains("spice")), "{args:?}");
        assert!(!args.iter().any(|a| a == "-serial" || a.starts_with("file:")), "{args:?}");
    }

    // a label runs the label's current image, never a previous one; a hash
    // runs exactly that image or nothing
    #[test]
    fn a_label_takes_its_current_image_and_a_hash_only_its_own() {
        let input = |image: &str| -> Input {
            serde_json::from_value(serde_json::json!({
                "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
                "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
                "workflow_digest": "d".repeat(64), "job_name": "test",
                "engine_revision": commonty_ci_client::ENGINE_REV,
                "target": {"os": "Linux", "architecture": "X86_64", "image": image, "entitlements": []},
                "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
                "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
                "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main",
                "secrets": []
            }))
            .unwrap()
        };
        let image = |name: &str, previous| Image {
            path: "/image.qcow2".into(),
            os: Os::Linux,
            architecture: Architecture::X86_64,
            firmware: None,
            virtual_size: 1 << 20,
            name: Some(name.into()),
            previous,
        };
        let installed = Installed {
            qemu: "/qemu".into(),
            qemu_img: "/qemu-img".into(),
            images: BTreeMap::from([
                ("1".repeat(64), image("commonty", true)),
                ("2".repeat(64), image("commonty", false)),
                ("3".repeat(64), image("nixos", false)),
            ]),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30,
            windows: None,
        };
        assert_eq!(installed.image(&input("commonty")).unwrap().0, &"2".repeat(64));
        assert_eq!(installed.image(&input(&"1".repeat(64))).unwrap().0, &"1".repeat(64));
        assert!(installed.image(&input("android")).is_err());
        assert!(installed.image(&input(&"4".repeat(64))).is_err());
        assert!(installed.image(&input("Not A Label")).is_err());
    }
}

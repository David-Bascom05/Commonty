//! Fixed installed VM adapter, on QEMU or Cloud Hypervisor (docs/design/ci.md,
//! VM engines). All workflow execution occurs in the guest; the controller
//! never provides a host executable, mount, device or argument.
use commonty_ci_client::{Architecture, Input, Network, Os};
use commonty_vmm::{ch, Engine, Engines};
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
    /// the engines its guest boots and talks on (QEMU's fw_cfg and
    /// virtio-serial; Cloud Hypervisor's disks and vsock): QEMU alone for
    /// an image made before Cloud Hypervisor
    #[serde(default = "commonty_vmm::qemu_only")]
    pub engines: Vec<Engine>,
}

/// Cloud Hypervisor, as installed with the box's release
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloudHypervisor {
    pub binary: PathBuf,
    /// its UEFI firmware (OVMF's CLOUDHV build)
    pub firmware: PathBuf,
    /// the user-mode network behind a job's NIC (commonty_vmm::passt)
    pub passt: PathBuf,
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
    /// whether the box's owner's own Linux jobs may run virtual machines
    /// (docs/design/ci.md, Nested virtualization). Never a stranger's
    #[serde(default = "allowed")]
    pub nested_virtualization: bool,
    /// none: QEMU runs every job
    #[serde(default)]
    pub cloud_hypervisor: Option<CloudHypervisor>,
    /// which engine runs Linux jobs and which Windows jobs
    #[serde(default)]
    pub engines: Engines,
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

fn allowed() -> bool {
    true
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

/// A Linux guest on Cloud Hypervisor (no fw_cfg, no virtio-serial): the
/// request on a read-only disk of this serial, starting with the
/// `WINDOWS_REQUEST` sector as a Windows guest's does, the source on one of
/// its own (still /dev/vdb), and the result on vsock to the host (CID 2)
pub const REQUEST_SERIAL: &str = "cmtci-request";
pub const SOURCE_SERIAL: &str = "cmtci-source";
pub const RESULT_PORT: u32 = 1027;
/// the job's VM: each attempt's vsock is its own Unix socket, so every VM
/// may have the same CID
pub const GUEST_CID: u32 = 3;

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

    /// The engine this job runs on: the box's choice for its OS, if its
    /// image boots there and the box has it; QEMU otherwise
    pub fn engine(&self, input: &Input, image: &str) -> Result<Engine, String> {
        let image = self.chosen(input, image)?;
        let installed: &[Engine] = if self.cloud_hypervisor.is_some() {
            &[Engine::Qemu, Engine::CloudHypervisor]
        } else {
            &[Engine::Qemu]
        };
        let engine = self.engines.pick(image.os == Os::Windows, &image.engines, installed);
        // no Windows image boots on Cloud Hypervisor yet: no virtio drivers
        // in it, and no Secure Boot without SMM (docs/design/ci.md, VM engines)
        if image.os == Os::Windows && engine == Engine::CloudHypervisor {
            return Err("Windows jobs do not run on Cloud Hypervisor yet".into());
        }
        Ok(engine)
    }

    /// The job's disk. On QEMU an overlay encrypted by QEMU with the job's
    /// key; on Cloud Hypervisor, which reads no encrypted qcow2, a plain
    /// overlay on the attempt's dataset, which ZFS encrypts with a key made
    /// for the attempt and never written (disks.rs)
    pub fn create_disk(
        &self,
        input: &Input,
        image: &str,
        disk: &Path,
        key: &Path,
        virtual_size: u64,
    ) -> Result<Command, String> {
        let engine = self.engine(input, image)?;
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
        command.env_clear().arg("create");
        if engine == Engine::CloudHypervisor {
            command.args(["-f", "qcow2", "-b"]).arg(&image.path).args(["-F", "qcow2"]);
        } else {
            command
                .arg("--object")
                .arg(format!("secret,id=jobkey,file={}", key.display()))
                .args(["-f", "qcow2", "-b"])
                .arg(&image.path)
                .args(["-F", "qcow2", "-o"])
                .arg("encrypt.format=luks,encrypt.key-secret=jobkey");
        }
        command.arg(disk).arg(virtual_size.to_string());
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
        // QEMU's default CPU has no VMX or SVM
        if self.host_os == Os::Linux && self.nested(input, image) {
            command.args(["-cpu", "host"]);
        }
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

/// As many files as Cloud Hypervisor opens beneath a disk (its
/// MAX_NESTING_DEPTH), one of them the image itself
const LAYERS_BENEATH: usize = 9;

/// The files a qcow2 image is over, nearest first: Cloud Hypervisor opens
/// each, and its Landlock rules allow only what is named to it (the full
/// Ubuntu image is a layer a build stage). Each must be in the Nix store or
/// the image's own folder, whatever a header says
fn backing_chain(image: &Path) -> Result<Vec<PathBuf>, String> {
    let folder = image.parent().ok_or("an image without a folder")?;
    let folder = folder.canonicalize().map_err(|e| format!("{}: {e}", folder.display()))?;
    let (mut beneath, mut at) = (Vec::new(), image.to_path_buf());
    while let Some(name) = backing_name(&at)? {
        if beneath.len() == LAYERS_BENEATH {
            return Err("the image has more layers than Cloud Hypervisor opens".into());
        }
        // a relative name is beside the file that names it
        at = at.parent().unwrap_or(Path::new("/")).join(name);
        let file = at.canonicalize().map_err(|e| format!("{}: {e}", at.display()))?;
        if !file.starts_with("/nix/store") && !file.starts_with(&folder) {
            return Err(format!("{} is beneath the image, outside the store and the image's folder", file.display()));
        }
        beneath.push(file);
    }
    Ok(beneath)
}

/// What a qcow2 file's header says it is over; None for one over nothing, and
/// for a raw file
fn backing_name(path: &Path) -> Result<Option<String>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let why = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = std::fs::File::open(path).map_err(why)?;
    let mut head = Vec::new();
    Read::by_ref(&mut file).take(20).read_to_end(&mut head).map_err(why)?;
    if head.len() < 20 || head[..4] != *b"QFI\xfb" {
        return Ok(None);
    }
    let offset = u64::from_be_bytes(head[8..16].try_into().expect("eight bytes"));
    let length = u32::from_be_bytes(head[16..20].try_into().expect("four bytes"));
    if offset == 0 || length == 0 {
        return Ok(None);
    }
    // qcow2's own limit on the name
    if length > 1023 {
        return Err(format!("{}: an odd backing file name", path.display()));
    }
    let mut name = vec![0; length as usize];
    file.seek(SeekFrom::Start(offset)).map_err(why)?;
    file.read_exact(&mut name).map_err(why)?;
    String::from_utf8(name).map(Some).map_err(|_| format!("{}: an odd backing file name", path.display()))
}

/// The job's cache overlay as one more disk of a QEMU Linux guest
#[cfg(target_os = "linux")]
pub fn attach_cache(command: &mut Command, overlay: &Path) -> Result<(), String> {
    safe_option_path(overlay)?;
    command
        .arg("-drive")
        .arg(format!("file={},format=qcow2,if=none,id=cache", overlay.display()))
        .args(["-device", &format!("virtio-blk-pci,drive=cache,serial={}", crate::CACHE_SERIAL)]);
    Ok(())
}

/// A Linux job on Cloud Hypervisor: passt for its network when it has one
/// (started first, its socket waited for), then the VM
pub struct ChLaunch {
    pub passt: Option<(Command, PathBuf)>,
    pub vm: Command,
}

impl Installed {
    /// A private job is the box owner's own (start.rs admits no other's):
    /// only theirs gets the CPU's virtualization, which lays the host
    /// kernel's nested KVM open to the guest
    fn nested(&self, input: &Input, image: &Image) -> bool {
        self.nested_virtualization && input.private && !input.fork && image.os == Os::Linux
    }

    /// A Linux job's VM on Cloud Hypervisor: seccomp and Landlock on, no
    /// console, no API socket (nothing talks to it; it runs and is killed),
    /// the serial port discarded; its disks (the overlay, the source and the
    /// request, both read-only), vsock for the result, and a NIC only for an
    /// outbound job (`commonty_vmm::passt`, under the same egress firewall)
    #[allow(clippy::too_many_arguments)]
    pub fn launch_ch(
        &self,
        input: &Input,
        image: &str,
        disk: &Path,
        request: &Path,
        source: &Path,
        vsock: &Path,
        net: &Path,
        // the job's cache overlay and the base it reads (cache.rs)
        cache: Option<(&Path, &Path)>,
    ) -> Result<ChLaunch, String> {
        let chosen = self.chosen(input, image)?;
        if self.engine(input, image)? != Engine::CloudHypervisor || chosen.os != Os::Linux {
            return Err("this job does not run on Cloud Hypervisor".into());
        }
        let installed = self.cloud_hypervisor.as_ref().ok_or("this box has no Cloud Hypervisor")?;
        let outbound = input.network == Network::Outbound;
        let beneath = backing_chain(&chosen.path)?;
        let mut machine = ch::Machine {
            firmware: &installed.firmware,
            cpus: input.requirements.cpu_millis.div_ceil(1000),
            nested: self.nested(input, chosen),
            // the same 256 MiB of the admitted memory left to the VMM as QEMU's
            memory_mib: input.requirements.memory_bytes / (1024 * 1024) - 256,
            disks: vec![
                ch::Disk { path: disk, format: ch::Format::Qcow2 { backing: true }, readonly: false, serial: None },
                ch::Disk { path: source, format: ch::Format::Raw, readonly: true, serial: Some(SOURCE_SERIAL) },
                ch::Disk { path: request, format: ch::Format::Raw, readonly: true, serial: Some(REQUEST_SERIAL) },
            ],
            net: outbound.then_some(ch::Net { socket: net, mac: "52:54:00:12:34:56" }),
            vsock: Some(ch::Vsock { cid: GUEST_CID, socket: vsock }),
            serial: None,
            // the image and every layer beneath it, each only read
            reads: std::iter::once(chosen.path.as_path()).chain(beneath.iter().map(PathBuf::as_path)).collect(),
            api: None,
            balloon: false,
        };
        if let Some((overlay, base)) = cache {
            machine.disks.push(ch::Disk { path: overlay, format: ch::Format::Qcow2 { backing: true }, readonly: false, serial: Some(crate::CACHE_SERIAL) });
            machine.reads.push(base);
        }
        let mut vm = Command::new(&installed.binary);
        vm.env_clear().args(machine.args()?);
        let passt = if outbound {
            Some((commonty_vmm::passt::command(&installed.passt, net)?, net.to_path_buf()))
        } else {
            None
        };
        Ok(ChLaunch { passt, vm })
    }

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
            // QEMU's own events, so the host can say why the guest ended
            "-qmp", "stdio",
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
                    engines: commonty_vmm::qemu_only(),
                },
            )]),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false,
            nested_virtualization: true,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30,
            windows: None, cloud_hypervisor: None, engines: Default::default(),
        };
        let p = |s: &str| PathBuf::from(format!("/run/commonty-ci-x/{s}"));
        let command = installed
            .launch(&input, &"e".repeat(64), &p("disk"), &p("key"), &p("request"), &p("source"), &p("output"))
            .unwrap();
        let args: Vec<String> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(!args.iter().any(|a| a == "-serial" || a.starts_with("file:")), "{args:?}");
        assert!(args.windows(2).any(|w| w[0] == "-nodefaults"));
        // nested virtualization: the owner's own job only, and only if the
        // box's owner leaves it on
        let cpu = |installed: &Installed, private: bool, fork: bool| {
            let mut input = input.clone();
            (input.private, input.fork) = (private, fork);
            let command = installed
                .launch(&input, &"e".repeat(64), &p("disk"), &p("key"), &p("request"), &p("source"), &p("output"))
                .unwrap();
            command.get_args().any(|a| a == "-cpu")
        };
        assert!(cpu(&installed, true, false));
        assert!(!cpu(&installed, false, false) && !cpu(&installed, true, true));
        let off = Installed { nested_virtualization: false, ..installed.clone() };
        assert!(!cpu(&off, true, false));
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
                    engines: commonty_vmm::qemu_only(),
                },
            )]),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false,
            nested_virtualization: true,
            maximum_cpu_millis: 2000,
            maximum_memory_bytes: 4 << 30,
            maximum_scratch_bytes: 1 << 30,
            windows: Some(WindowsFirmware { code: "/ovmf/code.fd".into(), vars: "/ovmf/vars.fd".into(), swtpm: "/swtpm".into() }),
            cloud_hypervisor: None,
            engines: Default::default(),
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
            engines: commonty_vmm::qemu_only(),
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
            nested_virtualization: true,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30,
            windows: None, cloud_hypervisor: None, engines: Default::default(),
        };
        assert_eq!(installed.image(&input("commonty")).unwrap().0, &"2".repeat(64));
        assert_eq!(installed.image(&input(&"1".repeat(64))).unwrap().0, &"1".repeat(64));
        assert!(installed.image(&input("android")).is_err());
        assert!(installed.image(&input(&"4".repeat(64))).is_err());
        assert!(installed.image(&input("Not A Label")).is_err());
    }

    // the same job on Cloud Hypervisor: seccomp and Landlock on, no console,
    // no API socket, its serial port discarded, its backing image only read,
    // and a NIC (behind passt) only for an outbound job
    #[test]
    fn cloud_hypervisor_launch_keeps_the_rules() {
        let input = |network: &str, os: &str| -> Input {
            serde_json::from_value(serde_json::json!({
                "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
                "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
                "workflow_digest": "d".repeat(64), "job_name": "test",
                "engine_revision": commonty_ci_client::ENGINE_REV,
                "target": {"os": os, "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
                "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
                "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
                "network": network, "effect": "Unknown", "event": "push", "branch": "main",
                "secrets": []
            }))
            .unwrap()
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("image.qcow2");
        std::fs::write(&file, "no layers beneath").unwrap();
        let installed = |os: Os, engines: Vec<Engine>, ch: bool| Installed {
            qemu: "/qemu".into(),
            qemu_img: "/qemu-img".into(),
            images: BTreeMap::from([(
                "e".repeat(64),
                Image { path: file.clone(), os, architecture: Architecture::X86_64, firmware: None, virtual_size: 1 << 20, name: None, previous: false, engines },
            )]),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false,
            nested_virtualization: true,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30,
            windows: None,
            cloud_hypervisor: ch.then(|| CloudHypervisor { binary: "/ch".into(), firmware: "/CLOUDHV.fd".into(), passt: "/passt".into() }),
            engines: Default::default(),
        };
        let both = vec![Engine::Qemu, Engine::CloudHypervisor];
        let e = "e".repeat(64);
        let p = |s: &str| PathBuf::from(format!("/run/commonty-ci-x/{s}"));
        let i = installed(Os::Linux, both.clone(), true);
        // Linux on Cloud Hypervisor by default; QEMU where the image or the box lacks it
        assert_eq!(i.engine(&input("None", "Linux"), &e).unwrap(), Engine::CloudHypervisor);
        assert_eq!(installed(Os::Linux, commonty_vmm::qemu_only(), true).engine(&input("None", "Linux"), &e).unwrap(), Engine::Qemu);
        assert_eq!(installed(Os::Linux, both.clone(), false).engine(&input("None", "Linux"), &e).unwrap(), Engine::Qemu);
        // Windows stays on QEMU
        assert_eq!(i.engines.pick(true, &both, &both), Engine::Qemu);
        let args = |c: &Command| -> Vec<String> { c.get_args().map(|a| a.to_string_lossy().into_owned()).collect() };
        let none = i.launch_ch(&input("None", "Linux"), &e, &p("disk"), &p("request.disk"), &p("source"), &p("vsock.sock"), &p("net.sock"), Some((&p("cache"), &p("base")))).unwrap();
        assert!(none.passt.is_none());
        let a = args(&none.vm);
        commonty_vmm::ch::check(&a, false, false).unwrap();
        let all = a.join(" ");
        assert!(!all.contains("--net") && all.contains("--serial null") && all.contains("--console off"), "{all}");
        assert!(all.contains(&format!("--landlock-rules path={},access=r", file.display())) && all.contains("serial=cmtci-request") && all.contains("cid=3"), "{all}");
        assert!(all.contains("nested=off") && all.contains("size=768M"), "{all}");
        let out = i.launch_ch(&input("Outbound", "Linux"), &e, &p("disk"), &p("request.disk"), &p("source"), &p("vsock.sock"), &p("net.sock"), Some((&p("cache"), &p("base")))).unwrap();
        let all = args(&out.vm).join(" ");
        assert!(all.contains("--net vhost_user=true,socket=/run/commonty-ci-x/net.sock") && all.contains("shared=on"), "{all}");
        let passt = args(&out.passt.unwrap().0).join(" ");
        assert!(passt.contains("--tcp-ports none") && passt.contains("--no-map-gw"), "{passt}");
        // a job's disk on Cloud Hypervisor is a plain overlay (its dataset is
        // encrypted, disks.rs); on QEMU, encrypted by QEMU
        let d = args(&i.create_disk(&input("None", "Linux"), &e, &p("disk"), &p("key"), 1 << 20).unwrap()).join(" ");
        assert!(!d.contains("encrypt") && d.contains(&format!("-b {}", file.display())), "{d}");
        let q = installed(Os::Linux, commonty_vmm::qemu_only(), true);
        let d = args(&q.create_disk(&input("None", "Linux"), &e, &p("disk"), &p("key"), 1 << 20).unwrap()).join(" ");
        assert!(d.contains("encrypt.format=luks"), "{d}");
        assert!(q.launch_ch(&input("None", "Linux"), &e, &p("disk"), &p("r"), &p("s"), &p("v"), &p("n"), None).is_err());
        assert!(i.launch_ch(&input("None", "Linux"), &e, &p("disk,x"), &p("r"), &p("s"), &p("v"), &p("n"), None).is_err());
    }

    /// A qcow2 header naming what it is over, as far as the walk reads
    fn layer(at: &Path, over: Option<&str>) {
        let mut b = b"QFI\xfb\0\0\0\x03".to_vec();
        b.extend(over.map_or(0u64, |_| 32).to_be_bytes());
        b.extend(over.map_or(0u32, |n| n.len() as u32).to_be_bytes());
        b.resize(32, 0);
        b.extend(over.unwrap_or("").as_bytes());
        std::fs::write(at, b).unwrap();
    }

    // every layer of an image is named to Landlock, for reading and nothing
    // more; one that lies elsewhere stops the launch
    #[test]
    fn cloud_hypervisor_reads_every_layer_of_an_image() {
        let dir = tempfile::tempdir().unwrap();
        let images = dir.path().canonicalize().unwrap().join("images");
        std::fs::create_dir(&images).unwrap();
        let at = |n: &str| images.join(n);
        // three beneath the top one, named whole and beside
        layer(&at("base"), None);
        layer(&at("one"), Some("base"));
        layer(&at("two"), Some(at("one").to_str().unwrap()));
        layer(&at("top.qcow2"), Some("two"));
        std::os::unix::fs::symlink(at("top.qcow2"), at("image.qcow2")).unwrap();
        assert_eq!(backing_chain(&at("image.qcow2")).unwrap(), [at("two"), at("one"), at("base")]);
        let installed: Installed = serde_json::from_value(serde_json::json!({
            "qemu": "/qemu", "qemu_img": "/qemu-img",
            "images": { "e".repeat(64): { "path": at("image.qcow2"), "os": "Linux", "architecture": "X86_64",
                "virtual_size": 1, "engines": ["cloud-hypervisor"] } },
            "host_os": "Linux", "host_architecture": "X86_64", "apple_hardware": false,
            "maximum_cpu_millis": 1000, "maximum_memory_bytes": 1u64 << 30, "maximum_scratch_bytes": 1u64 << 30,
            "cloud_hypervisor": { "binary": "/ch", "firmware": "/fw", "passt": "/passt" },
        }))
        .unwrap();
        let input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "a".repeat(64), "source": "b".repeat(64), "revision": "c".repeat(40),
            "workflow": ".github/workflows/ci.yml", "workflow_digest": "d".repeat(64), "job_name": "test",
            "engine_revision": commonty_ci_client::ENGINE_REV,
            "target": {"os": "Linux", "architecture": "X86_64", "image": "e".repeat(64), "entitlements": []},
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
            "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
            "network": "None", "effect": "Unknown", "event": "push", "branch": "main", "secrets": []
        }))
        .unwrap();
        let launch = || {
            let p = |s: &str| PathBuf::from(format!("/run/x/{s}"));
            installed.launch_ch(&input, &"e".repeat(64), &p("disk"), &p("request"), &p("source"), &p("vsock"), &p("net"), None)
        };
        let vm = launch().unwrap().vm;
        let args: Vec<String> = vm.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        commonty_vmm::ch::check(&args, false, false).unwrap();
        let rules: Vec<&str> = args.windows(2).filter(|w| w[0] == "--landlock-rules").map(|w| w[1].as_str()).collect();
        let want: Vec<String> = ["image.qcow2", "two", "one", "base"].iter().map(|n| format!("path={},access=r", at(n).display())).collect();
        assert_eq!(rules, want);
        // a layer outside the store and the folder, one that is gone, a loop
        layer(&dir.path().join("elsewhere"), None);
        layer(&at("one"), Some("../elsewhere"));
        assert!(launch().err().unwrap().contains("outside the store"));
        layer(&at("one"), Some("gone"));
        assert!(launch().is_err());
        layer(&at("one"), Some("two"));
        assert!(launch().err().unwrap().contains("more layers"));
    }
}

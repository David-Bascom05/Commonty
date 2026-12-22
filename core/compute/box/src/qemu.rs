// The commands that make, resize, rebuild and run a computer's VM. Paths are
// the box's own (`Dirs`); a path QEMU's option grammar could misread is
// refused.

use crate::computer::{Computer, OVERHEAD};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The internet NIC's MAC, so the guest tells it from its private networks'
pub const WAN_MAC: &str = "52:54:00:00:00:01";

pub struct Installed {
    pub qemu: PathBuf,
    pub qemu_img: PathBuf,
    /// the OS images, read-only, made ready by the box (one per Os)
    pub images: PathBuf,
    /// the box offers nested virtualisation
    pub nested: bool,
    /// disks QEMU leaves unencrypted: a computer on Cloud Hypervisor, whose
    /// disks are on a dataset ZFS encrypts with its key (crate::ch)
    pub plain: bool,
}

/// Where one computer's files are on the box. Both directories are root's
/// (0711): the computer's user owns its files in them but can put nothing
/// there, so nothing root opens can be a link it planted. Its sockets are in
/// `vm`, the only directory its user owns, which root never opens.
pub struct Dirs {
    /// its encrypted disks: root.qcow2 and home.qcow2
    pub disks: PathBuf,
    /// tmpfs: the disk key, the seed, and `vm`
    pub run: PathBuf,
}

impl Dirs {
    pub fn root(&self) -> PathBuf {
        self.disks.join("root.qcow2")
    }
    pub fn home(&self) -> PathBuf {
        self.disks.join("home.qcow2")
    }
    pub fn key(&self) -> PathBuf {
        self.run.join("disk.key")
    }
    pub fn seed(&self) -> PathBuf {
        self.run.join("seed.img")
    }
    /// the computer's user's own: QEMU's sockets
    pub fn vm(&self) -> PathBuf {
        self.run.join("vm")
    }
    pub fn qmp(&self) -> PathBuf {
        self.vm().join("qmp.sock")
    }
    pub fn agent(&self) -> PathBuf {
        self.vm().join("agent.sock")
    }
    pub fn console(&self) -> PathBuf {
        self.vm().join("console.sock")
    }
    /// a game server's runner (Os::Games): its game channel
    pub fn game(&self) -> PathBuf {
        self.vm().join("game.sock")
    }
    /// Cloud Hypervisor's (crate::ch): its REST API
    pub fn api(&self) -> PathBuf {
        self.vm().join("api.sock")
    }
    /// Cloud Hypervisor's vsock: the guest agent's and the game channel's way
    pub fn vsock(&self) -> PathBuf {
        self.vm().join("vsock.sock")
    }
    /// passt's, behind the internet NIC
    pub fn net(&self) -> PathBuf {
        self.vm().join("net.sock")
    }
    /// where the private networks' links are handed to the VM's supervisor
    pub fn links(&self) -> PathBuf {
        self.vm().join("links.sock")
    }
    /// The guest agent: a vsock port on Cloud Hypervisor (its vsock socket
    /// is there), a virtio-serial port's socket on QEMU
    pub fn agent_chan(&self) -> Chan {
        if std::fs::symlink_metadata(self.vsock()).is_ok() {
            Chan { socket: self.vsock(), port: Some(crate::ch::AGENT_PORT) }
        } else {
            Chan { socket: self.agent(), port: None }
        }
    }
    /// A game server's channel, the same way
    pub fn game_chan(&self) -> Chan {
        if std::fs::symlink_metadata(self.vsock()).is_ok() {
            Chan { socket: self.vsock(), port: Some(crate::ch::GAME_PORT) }
        } else {
            Chan { socket: self.game(), port: None }
        }
    }
}

/// A line into the guest: a socket in the computer's `vm` directory, and on
/// Cloud Hypervisor the guest's vsock port behind it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chan {
    pub socket: PathBuf,
    pub port: Option<u32>,
}

/// The game channel's name in the guest: /dev/virtio-ports/commonty.game.0
pub const GAME_PORT: &str = "commonty.game.0";

fn safe(path: &Path) -> Result<&str, String> {
    let text = path.to_str().ok_or("a path that is not UTF-8")?;
    if !path.is_absolute() || text.contains([',', '\n', '\0', '\r', '=']) {
        return Err(format!("a path QEMU could misread: {text}"));
    }
    Ok(text)
}

impl Installed {
    pub fn image(&self, c: &Computer) -> PathBuf {
        self.images.join(format!("{}.qcow2", c.os.label()))
    }

    fn secret(key: &Path) -> Result<String, String> {
        Ok(format!("secret,id=disk,file={}", safe(key)?))
    }

    /// The root disk, made from the OS image (a backing file read-only,
    /// so the image is shared and never written), encrypted with the
    /// computer's key. `image` is the box's own copy of `self.image(c)`: the
    /// disk names it by path, so it must outlive the OS release that brought it
    pub fn make_root(&self, c: &Computer, image: &Path, d: &Dirs) -> Result<Command, String> {
        c.check()?;
        let mut cmd = Command::new(&self.qemu_img);
        cmd.env_clear().arg("create");
        if !self.plain {
            cmd.arg("--object").arg(Self::secret(&d.key())?);
        }
        cmd.args(["-f", "qcow2", "-b"]).arg(safe(image)?).args(["-F", "qcow2"]);
        if !self.plain {
            cmd.args(["-o", "encrypt.format=luks,encrypt.key-secret=disk"]);
        }
        cmd.arg(safe(&d.root())?).arg(c.root_bytes.to_string());
        Ok(cmd)
    }

    /// The home disk, empty, encrypted with the same key
    pub fn make_home(&self, c: &Computer, d: &Dirs) -> Result<Command, String> {
        c.check()?;
        let mut cmd = Command::new(&self.qemu_img);
        cmd.env_clear().arg("create");
        if self.plain {
            cmd.args(["-f", "qcow2"]);
        } else {
            cmd.arg("--object").arg(Self::secret(&d.key())?).args(["-f", "qcow2", "-o", "encrypt.format=luks,encrypt.key-secret=disk"]);
        }
        cmd.arg(safe(&d.home())?).arg(c.home_bytes.to_string());
        Ok(cmd)
    }

    /// Grow a stopped computer's disks to the new settings (Computer::resize
    /// checked they only grow); a running one is grown through QMP
    pub fn grow(&self, from: &Computer, to: &Computer, d: &Dirs) -> Result<Vec<Command>, String> {
        from.resize(to)?;
        let mut out = Vec::new();
        for (disk, bytes, was) in [(d.root(), to.root_bytes, from.root_bytes), (d.home(), to.home_bytes, from.home_bytes)] {
            if bytes == was {
                continue;
            }
            let mut cmd = Command::new(&self.qemu_img);
            cmd.env_clear().arg("resize");
            if !self.plain {
                cmd.arg("--object").arg(Self::secret(&d.key())?);
            }
            cmd.arg("--image-opts").arg(self.opts(&disk)?).arg(bytes.to_string());
            out.push(cmd);
        }
        Ok(out)
    }

    /// What qemu-img sees in a disk, as JSON: its backing file and any
    /// external data file, checked before the box works on it
    pub fn info(&self, disk: &Path, d: &Dirs) -> Result<Command, String> {
        let mut cmd = Command::new(&self.qemu_img);
        cmd.env_clear().args(["info", "--output=json"]);
        if !self.plain {
            cmd.arg("--object").arg(Self::secret(&d.key())?);
        }
        cmd.arg("--image-opts").arg(self.opts(disk)?);
        Ok(cmd)
    }

    /// A disk named for qemu-img: always as qcow2, never probed
    fn opts(&self, disk: &Path) -> Result<String, String> {
        let mut o = format!("driver=qcow2,file.driver=file,file.filename={}", safe(disk)?);
        if !self.plain {
            o.push_str(",encrypt.key-secret=disk");
        }
        Ok(o)
    }

    /// Run the computer. The box starts it as the compute service's user, in
    /// a systemd scope capped at its admitted memory
    pub fn launch(&self, c: &Computer, d: &Dirs) -> Result<Command, String> {
        c.check()?;
        if c.nested && !self.nested {
            return Err("this box offers no nested virtualisation".into());
        }
        let mut cmd = Command::new(&self.qemu);
        cmd.env_clear().args([
            "-no-user-config",
            "-nodefaults",
            // no new processes, no privilege, no obsolete calls: an escape
            // from the guest into QEMU gets as little as can be taken away
            "-sandbox",
            "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny",
            "-display",
            "none",
            "-monitor",
            "none",
            "-machine",
            "q35,accel=kvm",
            "-cpu",
        ]);
        // without nested, the guest cannot run KVM itself
        cmd.arg(if c.nested { "host" } else { "host,vmx=off,svm=off" });
        cmd.arg("-smp").arg(c.cpu_millis.div_ceil(1000).to_string());
        let mib = c.memory >> 20;
        cmd.arg("-m").arg(format!("{mib}M"));
        cmd.arg("-object").arg(Self::secret(&d.key())?);
        cmd.arg("-drive").arg(format!(
            "file={},format=qcow2,encrypt.key-secret=disk,if=virtio,discard=unmap,detect-zeroes=unmap,node-name=root",
            safe(&d.root())?
        ));
        cmd.arg("-drive").arg(format!(
            "file={},format=qcow2,encrypt.key-secret=disk,if=virtio,discard=unmap,detect-zeroes=unmap,node-name=home",
            safe(&d.home())?
        ));
        // cloud-init's first-boot settings: the owner's SSH key, the home
        // disk mounted at /home, the guest agent; read-only
        cmd.arg("-drive").arg(format!("file={},format=raw,if=virtio,readonly=on", safe(&d.seed())?));
        // QEMU's user-mode network: outward only, every connection a socket
        // of the computer's user under the egress firewall; nothing forwarded
        // in. Its DNS relay would ask the box's resolvers (loopback or the
        // LAN, both refused), so the seed gives the guest public resolvers
        cmd.args(["-nic", &format!("user,model=virtio-net-pci,restrict=off,ipv6=off,mac={WAN_MAC}")]);
        // a port for each private network's NIC, added before the guest runs
        // (`qmp::start`), with QEMU's end of the link handed over QMP; until then
        // the guest waits (-S)
        for i in 0..c.networks.len() {
            cmd.args(["-device", &format!("pcie-root-port,id=pnport{i},chassis={}", i + 1)]);
        }
        cmd.arg("-S");
        cmd.arg("-qmp").arg(format!("unix:{},server=on,wait=off", safe(&d.qmp())?));
        cmd.arg("-chardev")
            .arg(format!("socket,id=qga,path={},server=on,wait=off", safe(&d.agent())?))
            .args(["-device", "virtio-serial", "-device", "virtserialport,chardev=qga,name=org.qemu.guest_agent.0"]);
        // a game server's runner speaks to the box on a port of its own,
        // the same JSON lines as its control socket (core/games/runner)
        if c.os == crate::computer::Os::Games {
            cmd.arg("-chardev")
                .arg(format!("socket,id=game,path={},server=on,wait=off", safe(&d.game())?))
                .args(["-device", &format!("virtserialport,chardev=game,name={GAME_PORT}")]);
        }
        // the rescue console: a socket, never a file
        cmd.arg("-chardev")
            .arg(format!("socket,id=console,path={},server=on,wait=off", safe(&d.console())?))
            .args(["-serial", "chardev:console"]);
        cmd.args(["-device", "virtio-rng-pci", "-device", "virtio-balloon-pci,free-page-reporting=on"]);
        Ok(cmd)
    }

    /// The scope's memory cap: the guest's and QEMU's own
    pub fn memory_max(c: &Computer) -> u64 {
        c.memory + OVERHEAD
    }

    /// `command` (QEMU) as a transient unit of the
    /// computer's own user `uid` (one of the box's range, never shared by two
    /// computers, so an escaped VM reaches no other computer's disks, key or
    /// sockets), confined to its own files
    /// `wait`: run it to its end, its output piped back (qemu-img)
    pub fn unit(systemd_run: &Path, unit: &str, uid: u32, c: &Computer, d: &Dirs, command: &Command, wait: bool) -> Result<Command, String> {
        if !unit.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("an odd unit name".into());
        }
        let mut cmd = Command::new(systemd_run);
        cmd.env_clear()
            .arg(format!("--unit={unit}"))
            .arg("--collect")
            .arg("--quiet")
            .arg(format!("--uid={uid}"))
            .arg(format!("--gid={uid}"))
            .arg(format!("--property=MemoryMax={}", Self::memory_max(c)))
            .arg(format!("--property=CPUQuota={}%", c.cpu_millis / 10));
        for p in [
            "NoNewPrivileges=yes",
            "PrivateTmp=yes",
            "ProtectSystem=strict",
            "ProtectHome=yes",
            "ProtectKernelTunables=yes",
            "ProtectKernelModules=yes",
            "ProtectControlGroups=yes",
            "RestrictSUIDSGID=yes",
            "LockPersonality=yes",
            "CapabilityBoundingSet=",
            "DevicePolicy=closed",
            "DeviceAllow=/dev/kvm rw",
            "SupplementaryGroups=kvm",
            // what a guest makes its QEMU say is capped
            "LogRateLimitIntervalSec=30s",
            "LogRateLimitBurst=200",
        ] {
            cmd.arg(format!("--property={p}"));
        }
        if wait {
            cmd.args(["--wait", "--pipe"]);
        }
        cmd.arg(format!("--property=ReadWritePaths={} {}", safe(&d.disks)?, safe(&d.vm())?));
        cmd.arg("--").arg(command.get_program());
        cmd.args(command.get_args());
        Ok(cmd)
    }
}

/// Save now (compute.md, Remote computers): the QMP and guest-agent
/// messages, in order. The guest's filesystems are frozen, the disks'
/// changed clusters since the last save are copied out by the bitmap, then
/// the guest is thawed; the copy goes to storage as encrypted chunks.
/// A private network's NIC, put on its port: QMP messages, in order, after
/// QEMU's end of the link was handed over as `pn<i>` (getfd). The netdev is
/// `socket`, not `stream`: `stream` finds its fd on a worker thread, where a
/// name given by getfd cannot be looked up ("Unable to parse FD number"), so
/// its link stayed down. Both frame each packet with a 4-byte length.
pub fn nic(i: usize, mac: &str) -> Result<Vec<String>, String> {
    if mac.len() != 17 || !mac.split(':').all(|b| b.len() == 2 && b.bytes().all(|c| c.is_ascii_hexdigit())) {
        return Err("an odd MAC".into());
    }
    Ok(vec![
        format!(r#"{{"execute":"netdev_add","arguments":{{"type":"socket","id":"pn{i}","fd":"pn{i}"}}}}"#),
        format!(r#"{{"execute":"device_add","arguments":{{"driver":"virtio-net-pci","id":"pnnic{i}","netdev":"pn{i}","mac":"{mac}","bus":"pnport{i}"}}}}"#),
    ])
}

pub fn save_now(save: u64) -> Vec<(&'static str, String)> {
    let bitmap = format!("save-{save}");
    vec![
        ("agent", r#"{"execute":"guest-fsfreeze-freeze"}"#.to_string()),
        (
            "qmp",
            format!(
                r#"{{"execute":"transaction","arguments":{{"actions":[{{"type":"block-dirty-bitmap-add","data":{{"node":"root","name":"{bitmap}","persistent":true}}}},{{"type":"block-dirty-bitmap-add","data":{{"node":"home","name":"{bitmap}","persistent":true}}}}]}}}}"#
            ),
        ),
        ("agent", r#"{"execute":"guest-fsfreeze-thaw"}"#.to_string()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computer::{Os, Where, GIB};

    fn computer() -> Computer {
        Computer {
            id: "0123456789abcdef".into(),
            name: "dev".into(),
            os: Os::Debian,
            cpu_millis: 1500,
            memory: 2 * GIB,
            root_bytes: 16 * GIB,
            home_bytes: 4 * GIB,
            place: Where::MyHardwareOnly,
            nested: false,
            networks: vec![],
        }
    }

    fn installed() -> Installed {
        Installed { qemu: "/q".into(), qemu_img: "/qi".into(), images: "/images".into(), nested: false, plain: false }
    }

    fn dirs() -> Dirs {
        Dirs { disks: "/data/compute/0123456789abcdef".into(), run: "/run/commonty-compute/0123456789abcdef".into() }
    }

    fn args(c: &Command) -> Vec<String> {
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn disks_are_encrypted_and_the_image_never_written() {
        let a = args(&installed().make_root(&computer(), &installed().image(&computer()), &dirs()).unwrap());
        assert!(a.iter().any(|x| x.contains("encrypt.format=luks")));
        assert!(a.contains(&"/images/debian.qcow2".to_string()));
        let h = args(&installed().make_home(&computer(), &dirs()).unwrap());
        assert!(h.iter().any(|x| x.contains("encrypt.format=luks")));
    }

    #[test]
    fn the_vm_has_no_console_file_display_or_forwarded_port() {
        let a = args(&installed().launch(&computer(), &dirs()).unwrap());
        let all = a.join(" ");
        assert!(!all.contains("hostfwd") && !all.contains("file:") && !all.contains("-vnc") && !all.contains("-spice"), "{all}");
        assert!(all.contains("user,model=virtio-net-pci") && !all.contains("vsock"), "no vsock at all");
        assert!(a.contains(&"-S".to_string()), "the guest waits for its NICs");
        assert!(!all.contains("pcie-root-port"), "no ports without networks");
        assert!(all.contains("-sandbox on,obsolete=deny,elevateprivileges=deny,spawn=deny"));
        assert!(all.contains("host,vmx=off,svm=off"), "no nested virtualisation unless asked");
        assert_eq!(a.iter().filter(|x| x.contains("encrypt.key-secret=disk")).count(), 2);
        assert!(all.contains("-smp 2"), "1.5 cores round up");
        assert!(!all.contains("commonty.game.0"), "the game channel is a game server's only");
        let g = args(&installed().launch(&Computer { os: Os::Games, ..computer() }, &dirs()).unwrap()).join(" ");
        assert!(
            g.contains("-chardev socket,id=game,path=/run/commonty-compute/0123456789abcdef/vm/game.sock,server=on,wait=off")
                && g.contains("-device virtserialport,chardev=game,name=commonty.game.0"),
            "{g}"
        );
    }

    #[test]
    fn a_port_and_a_nic_for_each_network() {
        let nic = |n: u8| crate::computer::Nic { network: format!("{n:064x}"), node: "dev.dana".into() };
        let c = Computer { networks: vec![nic(1), nic(2)], ..computer() };
        let all = args(&installed().launch(&c, &dirs()).unwrap()).join(" ");
        assert!(all.contains("pcie-root-port,id=pnport0,chassis=1") && all.contains("pcie-root-port,id=pnport1,chassis=2"), "{all}");
        let m = super::nic(1, "02:00:00:aa:bb:cc").unwrap().join(" ");
        assert!(m.contains(r#""type":"socket","id":"pn1","fd":"pn1""#) && m.contains(r#""bus":"pnport1""#) && m.contains("02:00:00:aa:bb:cc"), "{m}");
        assert!(super::nic(0, "02:00:00:aa:bb:cc\",\"x\":\"").is_err());
    }

    #[test]
    fn each_computer_its_own_user() {
        let q = installed().launch(&computer(), &dirs()).unwrap();
        let u = args(&Installed::unit(Path::new("/systemd-run"), "commonty-computer-0123456789abcdef", 62517, &computer(), &dirs(), &q, false).unwrap());
        assert!(u.contains(&"--uid=62517".to_string()) && u.contains(&"--property=NoNewPrivileges=yes".to_string()));
        assert!(u.iter().any(|a| a == "--property=ReadWritePaths=/data/compute/0123456789abcdef /run/commonty-compute/0123456789abcdef/vm"));
        assert!(Installed::unit(Path::new("/systemd-run"), "x;y", 1, &computer(), &dirs(), &q, false).is_err());
        assert!(u.contains(&"--property=LogRateLimitBurst=200".to_string()));
    }

    #[test]
    fn nested_only_where_offered() {
        let c = Computer { nested: true, ..computer() };
        assert!(installed().launch(&c, &dirs()).is_err());
        let i = Installed { nested: true, ..installed() };
        assert!(args(&i.launch(&c, &dirs()).unwrap()).contains(&"host".to_string()));
    }

    #[test]
    fn odd_paths_are_refused() {
        let d = Dirs { disks: "/data/x,file=/etc/shadow".into(), ..dirs() };
        assert!(installed().launch(&computer(), &d).is_err());
        let d = Dirs { run: "relative".into(), ..dirs() };
        assert!(installed().launch(&computer(), &d).is_err());
    }

    // on Cloud Hypervisor the disks are plain qcow2 (ZFS encrypts them):
    // no key handed to qemu-img, the backing file still the box's image
    #[test]
    fn plain_disks_for_cloud_hypervisor() {
        let i = Installed { plain: true, ..installed() };
        let r = args(&i.make_root(&computer(), Path::new("/images/debian-x.qcow2"), &dirs()).unwrap()).join(" ");
        assert!(!r.contains("encrypt") && !r.contains("secret") && r.contains("-b /images/debian-x.qcow2 -F qcow2"), "{r}");
        let h = args(&i.make_home(&computer(), &dirs()).unwrap()).join(" ");
        assert!(!h.contains("encrypt") && h.contains("-f qcow2"), "{h}");
        let n = args(&i.info(&dirs().home(), &dirs()).unwrap()).join(" ");
        assert!(n.contains("driver=qcow2,file.driver=file") && !n.contains("secret"), "{n}");
    }

    #[test]
    fn growing() {
        let to = Computer { root_bytes: 32 * GIB, ..computer() };
        assert_eq!(installed().grow(&computer(), &to, &dirs()).unwrap().len(), 1);
        let smaller = Computer { home_bytes: GIB, ..computer() };
        assert!(installed().grow(&computer(), &smaller, &dirs()).is_err());
    }

    #[test]
    fn save_now_freezes_then_thaws() {
        let s = save_now(7);
        assert_eq!(s.first().unwrap().1, r#"{"execute":"guest-fsfreeze-freeze"}"#);
        assert_eq!(s.last().unwrap().1, r#"{"execute":"guest-fsfreeze-thaw"}"#);
        assert!(s[1].1.contains("save-7"));
        serde_json::from_str::<serde_json::Value>(&s[1].1).unwrap();
    }
}

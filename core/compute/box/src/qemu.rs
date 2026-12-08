// The commands that make, resize, rebuild and run a computer's VM. Paths are
// the box's own (`Dirs`); a path QEMU's option grammar could misread is
// refused.

use crate::computer::{Computer, OVERHEAD};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Installed {
    pub qemu: PathBuf,
    pub qemu_img: PathBuf,
    /// the OS images, read-only, made ready by the box (one per Os)
    pub images: PathBuf,
    /// the box offers nested virtualisation
    pub nested: bool,
}

/// Where one computer's files are on the box
pub struct Dirs {
    /// its encrypted disks: root.qcow2 and home.qcow2
    pub disks: PathBuf,
    /// tmpfs: the disk key, the sockets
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
    pub fn qmp(&self) -> PathBuf {
        self.run.join("qmp.sock")
    }
    pub fn agent(&self) -> PathBuf {
        self.run.join("agent.sock")
    }
    pub fn console(&self) -> PathBuf {
        self.run.join("console.sock")
    }
    pub fn seed(&self) -> PathBuf {
        self.run.join("seed.img")
    }
}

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
    /// computer's key
    pub fn make_root(&self, c: &Computer, d: &Dirs) -> Result<Command, String> {
        c.check()?;
        let image = self.image(c);
        let mut cmd = Command::new(&self.qemu_img);
        cmd.env_clear()
            .args(["create", "--object"])
            .arg(Self::secret(&d.key())?)
            .args(["-f", "qcow2", "-b"])
            .arg(safe(&image)?)
            .args(["-F", "qcow2", "-o", "encrypt.format=luks,encrypt.key-secret=disk"])
            .arg(safe(&d.root())?)
            .arg(c.root_bytes.to_string());
        Ok(cmd)
    }

    /// The home disk, empty, encrypted with the same key
    pub fn make_home(&self, c: &Computer, d: &Dirs) -> Result<Command, String> {
        c.check()?;
        let mut cmd = Command::new(&self.qemu_img);
        cmd.env_clear()
            .args(["create", "--object"])
            .arg(Self::secret(&d.key())?)
            .args(["-f", "qcow2", "-o", "encrypt.format=luks,encrypt.key-secret=disk"])
            .arg(safe(&d.home())?)
            .arg(c.home_bytes.to_string());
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
            cmd.env_clear()
                .args(["resize", "--object"])
                .arg(Self::secret(&d.key())?)
                .arg("--image-opts")
                .arg(format!("driver=qcow2,file.filename={},encrypt.key-secret=disk", safe(&disk)?))
                .arg(bytes.to_string());
            out.push(cmd);
        }
        Ok(out)
    }

    /// Run the computer. The box starts it as the compute service's user, in
    /// a systemd scope capped at its admitted memory
    /// `cid`: the guest's vsock address, unique on the box (3 and up)
    pub fn launch(&self, c: &Computer, d: &Dirs, cid: u32) -> Result<Command, String> {
        c.check()?;
        if cid < 3 {
            return Err("vsock addresses below 3 are the host's".into());
        }
        if c.nested && !self.nested {
            return Err("this box offers no nested virtualisation".into());
        }
        let mut cmd = Command::new(&self.qemu);
        cmd.env_clear().args([
            "-no-user-config",
            "-nodefaults",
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
        cmd.arg("-m").arg(format!("{}M", c.memory >> 20));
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
        // of the service's user under the egress firewall; nothing forwarded in
        cmd.args(["-nic", "user,model=virtio-net-pci,restrict=off,ipv6=off"]);
        // the box reaches the guest's SSH over vsock (sshd on AF_VSOCK, as
        // systemd's ssh generator offers), never over a port
        cmd.args(["-device"]).arg(format!("vhost-vsock-pci,guest-cid={cid}"));
        cmd.arg("-qmp").arg(format!("unix:{},server=on,wait=off", safe(&d.qmp())?));
        cmd.arg("-chardev")
            .arg(format!("socket,id=qga,path={},server=on,wait=off", safe(&d.agent())?))
            .args(["-device", "virtio-serial", "-device", "virtserialport,chardev=qga,name=org.qemu.guest_agent.0"]);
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
}

/// Save now (compute.md, Remote computers): the QMP and guest-agent
/// messages, in order. The guest's filesystems are frozen, the disks'
/// changed clusters since the last save are copied out by the bitmap, then
/// the guest is thawed; the copy goes to storage as encrypted chunks.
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
        }
    }

    fn installed() -> Installed {
        Installed { qemu: "/q".into(), qemu_img: "/qi".into(), images: "/images".into(), nested: false }
    }

    fn dirs() -> Dirs {
        Dirs { disks: "/data/compute/0123456789abcdef".into(), run: "/run/commonty-compute/0123456789abcdef".into() }
    }

    fn args(c: &Command) -> Vec<String> {
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn disks_are_encrypted_and_the_image_never_written() {
        let a = args(&installed().make_root(&computer(), &dirs()).unwrap());
        assert!(a.iter().any(|x| x.contains("encrypt.format=luks")));
        assert!(a.contains(&"/images/debian.qcow2".to_string()));
        let h = args(&installed().make_home(&computer(), &dirs()).unwrap());
        assert!(h.iter().any(|x| x.contains("encrypt.format=luks")));
    }

    #[test]
    fn the_vm_has_no_console_file_display_or_forwarded_port() {
        let a = args(&installed().launch(&computer(), &dirs(), 3).unwrap());
        let all = a.join(" ");
        assert!(!all.contains("hostfwd") && !all.contains("file:") && !all.contains("-vnc") && !all.contains("-spice"), "{all}");
        assert!(all.contains("user,model=virtio-net-pci") && all.contains("guest-cid=3"));
        assert!(installed().launch(&computer(), &dirs(), 2).is_err());
        assert!(all.contains("host,vmx=off,svm=off"), "no nested virtualisation unless asked");
        assert_eq!(a.iter().filter(|x| x.contains("encrypt.key-secret=disk")).count(), 2);
        assert!(all.contains("-smp 2"), "1.5 cores round up");
    }

    #[test]
    fn nested_only_where_offered() {
        let c = Computer { nested: true, ..computer() };
        assert!(installed().launch(&c, &dirs(), 3).is_err());
        let i = Installed { nested: true, ..installed() };
        assert!(args(&i.launch(&c, &dirs(), 3).unwrap()).contains(&"host".to_string()));
    }

    #[test]
    fn odd_paths_are_refused() {
        let d = Dirs { disks: "/data/x,file=/etc/shadow".into(), ..dirs() };
        assert!(installed().launch(&computer(), &d, 3).is_err());
        let d = Dirs { run: "relative".into(), ..dirs() };
        assert!(installed().launch(&computer(), &d, 3).is_err());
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

//! Cloud Hypervisor's command line. Every VM it starts has seccomp and
//! Landlock on, no console, no display (it has none), no debug port, and
//! only the devices named here: virtio-blk disks, one virtio-net through a
//! vhost-user backend (passt, its sockets the VM user's), vsock when a
//! channel needs it, the serial port as a socket or discarded, a balloon and an
//! entropy source. No VFIO, virtio-fs, pmem, vDPA or user devices.
use crate::safe;
use std::path::Path;

/// A disk: the image's format named, never guessed from its first bytes
pub struct Disk<'a> {
    pub path: &'a Path,
    pub format: Format,
    pub readonly: bool,
    /// what the guest finds it by (/dev/disk/by-id/virtio-<serial>)
    pub serial: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Raw,
    /// a qcow2 overlay; `backing`: it names a read-only image beneath it
    Qcow2 { backing: bool },
}

/// The VM's internet NIC: a vhost-user backend's socket (`passt`)
pub struct Net<'a> {
    pub socket: &'a Path,
    pub mac: &'a str,
}

/// A vsock device whose host side is a Unix socket: the guest reaches only
/// `<socket>_<port>` files that exist, and nothing host-wide (no vhost_vsock)
pub struct Vsock<'a> {
    pub cid: u32,
    pub socket: &'a Path,
}

/// What a VM starts with
pub enum Boot<'a> {
    /// the firmware, which starts what the first disk holds
    Firmware(&'a Path),
    /// a kernel of the box's own, never one from outside; no firmware, whose
    /// seconds a visitor would wait for
    Kernel { kernel: &'a Path, initramfs: &'a Path, line: &'a str },
}

pub struct Machine<'a> {
    pub boot: Boot<'a>,
    pub cpus: u64,
    pub nested: bool,
    pub memory_mib: u64,
    pub disks: Vec<Disk<'a>>,
    pub net: Option<Net<'a>>,
    pub vsock: Option<Vsock<'a>>,
    /// the rescue console, a socket; none: the serial port's output goes
    /// nowhere (`null`: a guest that polls a missing UART spins, measured)
    pub serial: Option<&'a Path>,
    /// files beyond its configuration it reads: a qcow2 overlay's backing
    /// image (Landlock refuses it otherwise)
    pub reads: Vec<&'a Path>,
    /// the REST API's Unix socket, for a VM the box talks to while it runs;
    /// none: nothing can talk to it, it only runs and stops
    pub api: Option<&'a Path>,
    /// free memory given back to the host
    pub balloon: bool,
}

fn valid_mac(mac: &str) -> bool {
    mac.len() == 17 && mac.split(':').all(|b| b.len() == 2 && b.bytes().all(|c| c.is_ascii_hexdigit()))
}

fn serial_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

impl Machine<'_> {
    pub fn args(&self) -> Result<Vec<String>, String> {
        if self.cpus == 0 || self.cpus > 254 || self.memory_mib < 128 {
            return Err("an odd VM size".into());
        }
        let mut a: Vec<String> = vec![
            "--seccomp".into(),
            "true".into(),
            // Cloud Hypervisor confines itself to the files its
            // configuration names (and its own devices) once it has read it
            "--landlock".into(),
            "--console".into(),
            "off".into(),
            "--rng".into(),
            "src=/dev/urandom".into(),
        ];
        a.push("--serial".into());
        a.push(match self.serial {
            Some(p) => format!("socket={}", safe(p)?),
            None => "null".into(),
        });
        for r in &self.reads {
            a.push("--landlock-rules".into());
            a.push(format!("path={},access=r", safe(r)?));
        }
        match &self.boot {
            Boot::Firmware(f) => a.extend(["--firmware".into(), safe(f)?.into()]),
            Boot::Kernel { kernel, initramfs, line } => {
                a.extend(["--kernel".into(), safe(kernel)?.into(), "--initramfs".into(), safe(initramfs)?.into(), "--cmdline".into(), line.to_string()])
            }
        }
        a.push("--cpus".into());
        a.push(format!("boot={},nested={}", self.cpus, if self.nested { "on" } else { "off" }));
        a.push("--memory".into());
        // always shared (a memfd mapped shared, never a file): a vhost-user
        // backend reads and writes the guest's memory, and unshared, Cloud
        // Hypervisor 52 maps its memfd privately, so each page the guest
        // touches is charged twice to the VM's cgroup, its memfd's and its
        // private copy (measured: anon and shmem each the guest's size), so
        // a job writing hard was killed by its cap below its own memory
        a.push(format!("size={}M,shared=on", self.memory_mib));
        if self.disks.is_empty() {
            return Err("a VM without a disk".into());
        }
        for d in &self.disks {
            let mut o = format!("path={}", safe(d.path)?);
            match d.format {
                Format::Raw => o.push_str(",image_type=raw"),
                Format::Qcow2 { backing } => {
                    o.push_str(",image_type=qcow2");
                    o.push_str(if backing { ",backing_files=on" } else { ",backing_files=off" });
                }
            }
            if d.readonly {
                // nothing to punch holes in
                o.push_str(",readonly=on,sparse=off");
            }
            if let Some(s) = d.serial {
                if !serial_ok(s) {
                    return Err("an odd disk serial".into());
                }
                o.push_str(&format!(",serial={s}"));
            }
            a.push("--disk".into());
            a.push(o);
        }
        if let Some(n) = &self.net {
            if !valid_mac(n.mac) {
                return Err("an odd MAC".into());
            }
            a.push("--net".into());
            a.push(format!("vhost_user=true,socket={},vhost_mode=client,mac={}", safe(n.socket)?, n.mac));
        }
        if let Some(v) = &self.vsock {
            // 0-2 are the hypervisor's, the host's and local; u32::MAX any
            if v.cid < 3 || v.cid == u32::MAX {
                return Err("an odd vsock CID".into());
            }
            a.push("--vsock".into());
            a.push(format!("cid={},socket={}", v.cid, safe(v.socket)?));
        }
        if self.balloon {
            a.push("--balloon".into());
            a.push("size=0,free_page_reporting=on".into());
        }
        if let Some(p) = self.api {
            a.push("--api-socket".into());
            a.push(format!("path={}", safe(p)?));
        }
        checked(&a, self.api.is_some(), self.serial.is_some(), matches!(self.boot, Boot::Kernel { .. }))?;
        Ok(a)
    }
}

/// The rules every Cloud Hypervisor command keeps, checked on the finished
/// arguments: seccomp and Landlock on; the console off; the serial port off
/// or a socket (`serial`), never a file, pty or tty; no API socket unless
/// the VM is one the box talks to (`api`); no device beyond disks, one NIC,
/// vsock, balloon and entropy; no kernel given from outside the image
pub fn check(args: &[String], api: bool, serial: bool) -> Result<(), String> {
    checked(args, api, serial, false)
}

// `kernel`: the box starts one of its own, and then no firmware
fn checked(args: &[String], api: bool, serial: bool, kernel: bool) -> Result<(), String> {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| args.windows(2).find(|w| w[0] == flag).map(|w| w[1].as_str());
    if value("--seccomp") != Some("true") {
        return Err("seccomp is not on".into());
    }
    if !has("--landlock") {
        return Err("Landlock is not on".into());
    }
    if value("--console") != Some("off") {
        return Err("the console is not off".into());
    }
    match value("--serial") {
        Some("off") | Some("null") => {}
        Some(s) if serial && s.starts_with("socket=/") => {}
        _ => return Err("the serial port is neither off nor a socket".into()),
    }
    if has("--api-socket") != api {
        return Err("an API socket where none belongs, or none where one does".into());
    }
    if !value("--memory").is_some_and(|m| m.split(',').any(|o| o == "shared=on")) {
        return Err("guest memory not shared: charged twice to the VM's cap".into());
    }
    if args.iter().filter(|a| *a == "--net").count() > 1 {
        return Err("more than one NIC at boot".into());
    }
    let allowed = [
        "--seccomp", "--landlock", "--landlock-rules", "--console", "--serial", "--rng", "--cpus", "--memory", "--disk", "--net", "--vsock", "--balloon",
        "--api-socket",
    ];
    let starts: &[&str] = if kernel { &["--kernel", "--initramfs", "--cmdline"] } else { &["--firmware"] };
    if !starts.iter().all(|a| has(a)) {
        return Err("nothing to start with".into());
    }
    for a in args.iter().filter(|a| a.starts_with("--")) {
        if !allowed.contains(&a.as_str()) && !starts.contains(&a.as_str()) {
            return Err(format!("{a} is not something a Commonty VM has"));
        }
    }
    for w in args.windows(2).filter(|w| w[0] == "--landlock-rules") {
        if !w[1].ends_with(",access=r") {
            return Err("Landlock gives a VM more than reading beyond its own files".into());
        }
    }
    for w in args.windows(2).filter(|w| w[0] == "--net") {
        if !w[1].starts_with("vhost_user=true,") || w[1].contains("tap=") || w[1].contains("fd=") {
            return Err("a NIC that is not the vhost-user backend's".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine<'a>(p: &'a Path) -> Machine<'a> {
        Machine {
            boot: Boot::Firmware(p),
            cpus: 2,
            nested: false,
            memory_mib: 1024,
            disks: vec![Disk { path: p, format: Format::Qcow2 { backing: true }, readonly: false, serial: None }],
            net: None,
            vsock: None,
            serial: None,
            reads: vec![],
            api: None,
            balloon: false,
        }
    }

    #[test]
    fn hardened_and_bare() {
        let p = Path::new("/run/x/disk");
        let a = machine(p).args().unwrap();
        let all = a.join(" ");
        assert!(all.contains("--seccomp true") && all.contains("--landlock") && all.contains("--console off"), "{all}");
        assert!(all.contains("--serial null") && !all.contains("--api-socket"), "{all}");
        assert!(all.contains("nested=off") && all.contains("backing_files=on") && all.contains("size=1024M,shared=on"), "{all}");
        let n = Machine { net: Some(Net { socket: p, mac: "52:54:00:00:00:01" }), ..machine(p) }.args().unwrap().join(" ");
        assert!(n.contains("vhost_user=true,socket=/run/x/disk,vhost_mode=client"), "{n}");
    }

    #[test]
    fn the_guard_refuses_what_a_vm_must_not_have() {
        let p = Path::new("/run/x/disk");
        let good = machine(p).args().unwrap();
        let with = |from: &str, to: &str| -> Vec<String> { good.iter().map(|a| if a == from { to.to_string() } else { a.clone() }).collect() };
        assert!(check(&with("off", "tty"), false, false).is_err(), "a console");
        assert!(check(&with("null", "pty"), false, false).is_err(), "a serial pty");
        assert!(check(&with("size=1024M,shared=on", "size=1024M"), false, false).is_err(), "unshared memory");
        let r = Machine { reads: vec![p], ..machine(p) }.args().unwrap();
        assert!(check(&r, false, false).is_ok());
        let rw: Vec<String> = r.iter().map(|a| a.replace(",access=r", ",access=rw")).collect();
        assert!(check(&rw, false, false).is_err(), "Landlock write beyond its files");
        assert!(check(&with("true", "false"), false, false).is_err(), "no seccomp");
        let mut l = good.clone();
        l.retain(|a| a != "--landlock");
        assert!(check(&l, false, false).is_err(), "no Landlock");
        for extra in [["--device", "path=/sys/bus/pci/x"], ["--fs", "tag=a,socket=/s"], ["--kernel", "/k"], ["--pmem", "file=/f"], ["--debug-console", "pty"]] {
            let mut x = good.clone();
            x.extend(extra.iter().map(|s| s.to_string()));
            assert!(check(&x, false, false).is_err(), "{extra:?}");
        }
        let mut t = good.clone();
        t.extend(["--net".to_string(), "tap=tap0".to_string()]);
        assert!(check(&t, false, false).is_err(), "a tap NIC");
        let mut s = good.clone();
        s.extend(["--api-socket".to_string(), "path=/a".to_string()]);
        assert!(check(&s, false, false).is_err(), "an API socket on a VM that takes no talk");
        let f = Machine { serial: Some(p), ..machine(p) }.args().unwrap();
        assert!(check(&f, false, true).is_ok());
        let file: Vec<String> = f.iter().map(|a| if a.starts_with("socket=") { "file=/tmp/x".into() } else { a.clone() }).collect();
        assert!(check(&file, false, true).is_err(), "a console file");
    }

    // a VM that starts from an image is never given a kernel; one that is given
    // one keeps every other rule
    #[test]
    fn a_kernel_changes_nothing_else() {
        let p = Path::new("/run/x/disk");
        let k = Machine { boot: Boot::Kernel { kernel: p, initramfs: p, line: "quiet panic=-1" }, ..machine(p) }.args().unwrap();
        assert!(check(&k, false, false).is_err());
        assert!(checked(&machine(p).args().unwrap(), false, false, true).is_err());
        let at = k.iter().position(|a| a == "--kernel").unwrap();
        assert_eq!(k[at..at + 6], ["--kernel", "/run/x/disk", "--initramfs", "/run/x/disk", "--cmdline", "quiet panic=-1"]);
        let mut rest = k.clone();
        rest.splice(at..at + 6, ["--firmware".to_string(), "/run/x/disk".to_string()]);
        assert_eq!(rest, machine(p).args().unwrap());
    }

    #[test]
    fn odd_input_is_refused() {
        let p = Path::new("/run/x/disk");
        assert!(Machine { boot: Boot::Firmware(Path::new("/a,b")), ..machine(p) }.args().is_err());
        assert!(Machine { boot: Boot::Kernel { kernel: p, initramfs: Path::new("/a,b"), line: "" }, ..machine(p) }.args().is_err());
        assert!(Machine { net: Some(Net { socket: p, mac: "52:54:00:00:00:01,x" }), ..machine(p) }.args().is_err());
        assert!(Machine { vsock: Some(Vsock { cid: 2, socket: p }), ..machine(p) }.args().is_err());
        assert!(Machine { cpus: 0, ..machine(p) }.args().is_err());
        let d = Disk { path: p, format: Format::Raw, readonly: true, serial: Some("a,b") };
        assert!(Machine { disks: vec![d], ..machine(p) }.args().is_err());
        assert!(Machine { disks: vec![], ..machine(p) }.args().is_err());
    }
}

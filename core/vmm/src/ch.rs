//! Cloud Hypervisor's command line. Every VM it starts has seccomp and
//! Landlock on, no console, no display (it has none), no debug port, and
//! only the devices named here: virtio-blk disks, one virtio-net through a
//! vhost-user backend (passt, its sockets the VM user's), a NIC on a tap
//! the box made for each private network (handed over as a descriptor, never
//! opened by name), vsock when a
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
    /// what the API names it by (`vm.resize-disk`)
    pub id: Option<&'a str>,
}

/// A NIC on a tap device the box made, its descriptor inherited at `fd`
pub struct Tap<'a> {
    pub fd: i32,
    pub mac: &'a str,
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

pub struct Machine<'a> {
    pub firmware: &'a Path,
    pub cpus: u64,
    pub nested: bool,
    pub memory_mib: u64,
    pub disks: Vec<Disk<'a>>,
    pub net: Option<Net<'a>>,
    pub taps: Vec<Tap<'a>>,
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
        a.push("--firmware".into());
        a.push(safe(self.firmware)?.into());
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
            if let Some(i) = d.id {
                if !serial_ok(i) {
                    return Err("an odd disk id".into());
                }
                o.push_str(&format!(",id={i}"));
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
        if self.taps.len() > 4 {
            return Err("more than four private networks".into());
        }
        for (i, t) in self.taps.iter().enumerate() {
            if !valid_mac(t.mac) || t.fd < 3 {
                return Err("an odd private network NIC".into());
            }
            a.push("--net".into());
            a.push(format!("fd=[{}],mac={},id=pn{i}", t.fd, t.mac));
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
        check(&a, self.api.is_some(), self.serial.is_some(), self.taps.len())?;
        Ok(a)
    }
}

/// The rules every Cloud Hypervisor command keeps, checked on the finished
/// arguments: seccomp and Landlock on; the console off; the serial port off
/// or a socket (`serial`), never a file, pty or tty; no API socket unless
/// the VM is one the box talks to (`api`); no device beyond disks, one
/// vhost-user NIC and `taps` NICs on descriptors the box handed over, vsock,
/// balloon and entropy; no kernel given from outside the image
pub fn check(args: &[String], api: bool, serial: bool, taps: usize) -> Result<(), String> {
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
    let nets: Vec<&str> = args.windows(2).filter(|w| w[0] == "--net").map(|w| w[1].as_str()).collect();
    let vhost = nets.iter().filter(|n| n.starts_with("vhost_user=true,")).count();
    let fds = nets.iter().filter(|n| n.starts_with("fd=[")).count();
    if vhost > 1 || fds != taps || vhost + fds != nets.len() {
        return Err("a NIC that is neither the vhost-user backend's nor a private network's".into());
    }
    if nets.iter().any(|n| n.contains("tap=") || n.contains("ip=") || (n.starts_with("vhost_user") && n.contains("fd="))) {
        return Err("a NIC on a tap named or configured by the VM".into());
    }
    let allowed = [
        "--seccomp", "--landlock", "--landlock-rules", "--console", "--serial", "--rng", "--firmware", "--cpus", "--memory", "--disk", "--net",
        "--vsock", "--balloon", "--api-socket",
    ];
    for a in args.iter().filter(|a| a.starts_with("--")) {
        if !allowed.contains(&a.as_str()) {
            return Err(format!("{a} is not something a Commonty VM has"));
        }
    }
    for w in args.windows(2).filter(|w| w[0] == "--landlock-rules") {
        if !w[1].ends_with(",access=r") {
            return Err("Landlock gives a VM more than reading beyond its own files".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine<'a>(p: &'a Path) -> Machine<'a> {
        Machine {
            firmware: p,
            cpus: 2,
            nested: false,
            memory_mib: 1024,
            disks: vec![Disk { path: p, format: Format::Qcow2 { backing: true }, readonly: false, serial: None, id: None }],
            net: None,
            taps: vec![],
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
        assert!(check(&with("off", "tty"), false, false, 0).is_err(), "a console");
        assert!(check(&with("null", "pty"), false, false, 0).is_err(), "a serial pty");
        assert!(check(&with("size=1024M,shared=on", "size=1024M"), false, false, 0).is_err(), "unshared memory");
        let r = Machine { reads: vec![p], ..machine(p) }.args().unwrap();
        assert!(check(&r, false, false, 0).is_ok());
        let rw: Vec<String> = r.iter().map(|a| a.replace(",access=r", ",access=rw")).collect();
        assert!(check(&rw, false, false, 0).is_err(), "Landlock write beyond its files");
        assert!(check(&with("true", "false"), false, false, 0).is_err(), "no seccomp");
        let mut l = good.clone();
        l.retain(|a| a != "--landlock");
        assert!(check(&l, false, false, 0).is_err(), "no Landlock");
        for extra in [["--device", "path=/sys/bus/pci/x"], ["--fs", "tag=a,socket=/s"], ["--kernel", "/k"], ["--pmem", "file=/f"], ["--debug-console", "pty"]] {
            let mut x = good.clone();
            x.extend(extra.iter().map(|s| s.to_string()));
            assert!(check(&x, false, false, 0).is_err(), "{extra:?}");
        }
        let mut t = good.clone();
        t.extend(["--net".to_string(), "tap=tap0".to_string()]);
        assert!(check(&t, false, false, 0).is_err(), "a tap NIC");
        let mut s = good.clone();
        s.extend(["--api-socket".to_string(), "path=/a".to_string()]);
        assert!(check(&s, false, false, 0).is_err(), "an API socket on a VM that takes no talk");
        let f = Machine { serial: Some(p), ..machine(p) }.args().unwrap();
        assert!(check(&f, false, true, 0).is_ok());
        let file: Vec<String> = f.iter().map(|a| if a.starts_with("socket=") { "file=/tmp/x".into() } else { a.clone() }).collect();
        assert!(check(&file, false, true, 0).is_err(), "a console file");
    }

    // a private network's NIC only on a descriptor the box handed over
    #[test]
    fn private_networks_on_handed_taps() {
        let p = Path::new("/run/x/disk");
        let m = Machine { taps: vec![Tap { fd: 3, mac: "02:00:00:aa:bb:cc" }], api: Some(p), serial: Some(p), ..machine(p) };
        let a = m.args().unwrap();
        assert!(a.join(" ").contains("--net fd=[3],mac=02:00:00:aa:bb:cc,id=pn0"), "{a:?}");
        check(&a, true, true, 1).unwrap();
        assert!(check(&a, true, true, 0).is_err(), "a tap NIC not asked for");
        let named: Vec<String> = a.iter().map(|x| x.replace("fd=[3]", "tap=eth0")).collect();
        assert!(check(&named, true, true, 1).is_err(), "a tap opened by name");
        assert!(Machine { taps: vec![Tap { fd: 1, mac: "02:00:00:aa:bb:cc" }], ..machine(p) }.args().is_err());
    }

    #[test]
    fn odd_input_is_refused() {
        let p = Path::new("/run/x/disk");
        assert!(Machine { firmware: Path::new("/a,b"), ..machine(p) }.args().is_err());
        assert!(Machine { net: Some(Net { socket: p, mac: "52:54:00:00:00:01,x" }), ..machine(p) }.args().is_err());
        assert!(Machine { vsock: Some(Vsock { cid: 2, socket: p }), ..machine(p) }.args().is_err());
        assert!(Machine { cpus: 0, ..machine(p) }.args().is_err());
        let d = Disk { path: p, format: Format::Raw, readonly: true, serial: Some("a,b"), id: None };
        assert!(Machine { disks: vec![d], ..machine(p) }.args().is_err());
        assert!(Machine { disks: vec![], ..machine(p) }.args().is_err());
    }
}

//! A LUKS container on a disk that is held (`permit::Held`), opened with the
//! system's own cryptsetup: to read it for a backup or the check, or to write
//! its content back.
//!
//! While a disk is held, the system opens nothing on it, and cryptsetup is
//! refused as well. The container is given to it as a loop device over its
//! stretch of the disk, made from the opening that holds the disk: no name is
//! looked up, a clone with the same UUID cannot be taken for it, and the disk is
//! not let go for a moment. The loop device goes to the disk itself and not to
//! the system's memory of it, so what is read back comes from there; and it is
//! gone with its last user, also when this program ends early.
//!
//! Needs root and `cryptsetup`.
use crate::bytes::{FileDev, ReadAt, WriteAt};
use crate::permit::Handle;
use crate::usedmap::Place;
use crate::{Error, Result};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use std::process::{Command, Stdio};

/// Open for as long as it lives; closed when dropped
pub struct Container {
    // let go before the mapping is closed
    dev: Option<FileDev>,
    name: String,
    // dropped last
    _stretch: Stretch,
}

// linux/loop.h
const LOOP_CTL_GET_FREE: libc::c_ulong = 0x4c82;
const LOOP_CONFIGURE: libc::c_ulong = 0x4c0a;
const READ_ONLY: u32 = 1;
const AUTOCLEAR: u32 = 4;
const DIRECT_IO: u32 = 16;

#[repr(C)]
struct LoopConfig {
    fd: u32,
    block_size: u32,
    // struct loop_info64
    device: u64,
    inode: u64,
    rdevice: u64,
    offset: u64,
    size_limit: u64,
    number: u32,
    encrypt_type: u32,
    encrypt_key_size: u32,
    flags: u32,
    file_name: [u8; 64],
    crypt_name: [u8; 64],
    encrypt_key: [u8; 32],
    init: [u64; 2],
    reserved: [u64; 8],
}

// A loop device over a part of a disk, for as long as somebody has it open
struct Stretch {
    _open: File,
    path: String,
}

impl Stretch {
    fn new(disk: RawFd, start: u64, len: u64, sector: u32, write: bool) -> Result<Self> {
        let control = OpenOptions::new().read(true).write(true).open("/dev/loop-control")?;
        for _ in 0..16 {
            // SAFETY: a request without an argument, on an open descriptor
            let n = unsafe { libc::ioctl(control.as_raw_fd(), LOOP_CTL_GET_FREE as _) };
            if n < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let path = format!("/dev/loop{n}");
            let open = OpenOptions::new().read(true).write(write).open(&path)?;
            let config = LoopConfig {
                fd: disk as u32,
                block_size: sector,
                device: 0,
                inode: 0,
                rdevice: 0,
                offset: start,
                size_limit: len,
                number: 0,
                encrypt_type: 0,
                encrypt_key_size: 0,
                flags: AUTOCLEAR | DIRECT_IO | if write { 0 } else { READ_ONLY },
                file_name: [0; 64],
                crypt_name: [0; 64],
                encrypt_key: [0; 32],
                init: [0; 2],
                reserved: [0; 8],
            };
            // SAFETY: the structure this request reads, laid out as the kernel's
            if unsafe { libc::ioctl(open.as_raw_fd(), LOOP_CONFIGURE as _, &config) } == 0 {
                return Ok(Stretch { _open: open, path });
            }
            let e = std::io::Error::last_os_error();
            // somebody else took it in between
            if e.raw_os_error() != Some(libc::EBUSY) {
                return Err(e.into());
            }
        }
        Err(Error::Refused("no loop device is free".into()))
    }
}

fn run(program: &str, args: &[&str], input: &[u8]) -> Result<()> {
    let failed = |why: String| Error::Refused(format!("{program}: {why}"));
    let mut child = Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| failed(e.to_string()))?;
    // one that ends before it read all says why itself
    let _ = child.stdin.take().expect("piped").write_all(input);
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(failed(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(())
}

impl Container {
    /// The container at a place of a held disk with sectors of `sector` bytes;
    /// `write`: to be written to as well
    pub fn open(disk: &Handle, at: &Place, sector: u32, passphrase: &[u8], write: bool) -> Result<Self> {
        let stretch = Stretch::new(disk.0.as_raw_fd(), at.start, at.len, sector, write)?;
        let name = format!("commonty-backup-{}", stretch.path.rsplit('/').next().unwrap_or_default());
        let mut args = vec!["open", "--type=luks", "--key-file=-"];
        if !write {
            args.push("--readonly");
        }
        args.extend([stretch.path.as_str(), &name]);
        run("cryptsetup", &args, passphrase)?;
        let mut c = Container { dev: None, name, _stretch: stretch };
        let path = Path::new("/dev/mapper").join(&c.name);
        c.dev = Some(if write { FileDev::open_rw(&path)? } else { FileDev::open(&path)? });
        Ok(c)
    }
    fn dev(&self) -> &FileDev {
        self.dev.as_ref().expect("until it is dropped")
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        self.dev = None;
        let _ = Command::new("cryptsetup").args(["close", &self.name]).status();
    }
}

impl ReadAt for Container {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.dev().read_at(off, buf)
    }
    fn size(&self) -> u64 {
        ReadAt::size(self.dev())
    }
}

impl WriteAt for Container {
    fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
        self.dev.as_mut().expect("until it is dropped").write_at(off, data)
    }
    fn size(&self) -> u64 {
        ReadAt::size(self)
    }
    fn settle(&mut self) -> std::io::Result<()> {
        self.dev.as_mut().expect("until it is dropped").settle()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permit::Held;

    // Root and loop devices: runs where COMMONTY_BACKUP_LOOP is set
    #[test]
    fn a_stretch_of_a_held_disk_is_that_disks() {
        assert_eq!(std::mem::size_of::<LoopConfig>(), 304);
        if std::env::var_os("COMMONTY_BACKUP_LOOP").is_none() {
            eprintln!("skipped: COMMONTY_BACKUP_LOOP is not set");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("disk");
        std::fs::write(&image, vec![1u8; 4 << 20]).unwrap();
        // a disk in the kernel's eyes, and held as one
        let file = OpenOptions::new().read(true).write(true).open(&image).unwrap();
        let disk = Stretch::new(file.as_raw_fd(), 0, 4 << 20, 512, true).unwrap();
        let held = Held::open(Path::new(&disk.path), "A", "M", 512).unwrap();
        assert!(FileDev::open_rw(Path::new(&disk.path)).is_err(), "it is held");
        let part = Stretch::new(held.handle().unwrap().0.as_raw_fd(), 1 << 20, 1 << 20, 512, true).unwrap();
        let mut p = FileDev::open_rw(Path::new(&part.path)).unwrap();
        assert_eq!(ReadAt::size(&p), 1 << 20);
        p.write_at(4096, &[7; 4096]).unwrap();
        p.settle().unwrap();
        assert_eq!(held.read_vec((1 << 20) + 4096, 4097).unwrap(), [&[7u8; 4096][..], &[1]].concat());
        // to be read only
        let part = Stretch::new(held.handle().unwrap().0.as_raw_fd(), 1 << 20, 1 << 20, 512, false).unwrap();
        assert!(OpenOptions::new().write(true).open(&part.path).and_then(|f| std::os::unix::fs::FileExt::write_all_at(&f, &[1; 512], 0)).is_err());
        // gone with its last user
        let name = part.path.replace("/dev/", "/sys/block/") + "/loop";
        drop(part);
        assert!(!Path::new(&name).exists());
    }
}

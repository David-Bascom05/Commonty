//! The drive on `/dev/fuse` (files-drive.md, Who serves it: Linux),
//! mounted at ~/Commonty without root through the system's `fusermount3`,
//! for this user only (no `allow_other`, the top 0700). Names and
//! attributes are answered on the session's thread from memory; anything
//! that may wait (reads, writes, opens that wait for the unlock) on a
//! thread of its own, so a slow box never holds up a listing.
use super::fs::{Fs, KEEP};
use fuser::{
    Errno, FileHandle, FileType, Filesystem, FopenFlags, Generation, INodeNo, LockOwner, Mode, OpenFlags, Owner, RenameFlags, ReplyAttr, ReplyCreate, ReplyData, ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyOpen,
    ReplyStatfs, ReplyWrite, ReplyXattr, Request, SecurityContext, SetAttr, WriteFlags, XattrFlags,
};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

// the kernel keeps names and attributes this long; a change from another
// device is told at once anyway (notify_inval_entry, notify_inval_inode)
const TTL: Duration = Duration::from_secs(1);

pub(crate) struct Fuse(pub Arc<Fs>);

fn off(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(f);
}

fn xattr(reply: ReplyXattr, size: u32, v: Result<Vec<u8>, Errno>) {
    match v {
        Ok(v) if size == 0 => reply.size(v.len() as u32),
        Ok(v) if v.len() > size as usize => reply.error(Errno::ERANGE),
        Ok(v) => reply.data(&v),
        Err(e) => reply.error(e),
    }
}

impl Filesystem for Fuse {
    fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        match self.0.lookup(parent.0, name) {
            Ok(a) => reply.entry(&TTL, &a, Generation(0)),
            Err(e) => reply.error(e),
        }
    }

    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        match self.0.getattr(ino.0) {
            Ok(a) => reply.attr(&TTL, &a),
            Err(e) => reply.error(e),
        }
    }

    fn setattr(&self, req: &Request, ino: INodeNo, changes: SetAttr, fh: Option<FileHandle>, _kill: bool, reply: ReplyAttr) {
        let Some(size) = changes.size else {
            // modes, owners and times are the drive's own: asked, nothing changes
            return match self.0.getattr(ino.0) {
                Ok(a) => reply.attr(&TTL, &a),
                Err(e) => reply.error(e),
            };
        };
        let fs = self.0.clone();
        let pid = req.pid();
        off(move || match fs.set_size(ino.0, size, fh.map(|f| f.0), pid) {
            Ok(a) => reply.attr(&TTL, &a),
            Err(e) => reply.error(e),
        });
    }

    fn readlink(&self, _req: &Request, _ino: INodeNo, reply: ReplyData) {
        reply.error(Errno::EINVAL);
    }

    #[allow(clippy::too_many_arguments)]
    fn mknod(&self, req: &Request, parent: INodeNo, name: &OsStr, kind: FileType, _mode: Mode, _umask: Mode, _rdev: u32, _owner: Owner, _sc: &[SecurityContext<'_>], reply: ReplyEntry) {
        // a plain file made by mknod is a new file; devices and pipes are refused
        if kind != FileType::RegularFile {
            return reply.error(self.0.refuse_link());
        }
        match self.0.create(parent.0, name, req.pid()).and_then(|(a, fh)| self.0.release(fh).map(|_| a)) {
            Ok(a) => reply.entry(&TTL, &a, Generation(0)),
            Err(e) => reply.error(e),
        }
    }

    fn mkdir(&self, req: &Request, parent: INodeNo, name: &OsStr, _mode: Mode, _umask: Mode, _owner: Owner, _sc: &[SecurityContext<'_>], reply: ReplyEntry) {
        match self.0.mkdir(parent.0, name, req.pid()) {
            Ok(a) => reply.entry(&TTL, &a, Generation(0)),
            Err(e) => reply.error(e),
        }
    }

    fn unlink(&self, req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        match self.0.unlink(parent.0, name, req.pid()) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        }
    }

    fn rmdir(&self, req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        match self.0.rmdir(parent.0, name, req.pid()) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        }
    }

    fn symlink(&self, _req: &Request, _parent: INodeNo, _name: &OsStr, _target: &Path, _owner: Owner, _sc: &[SecurityContext<'_>], reply: ReplyEntry) {
        reply.error(self.0.refuse_link());
    }

    #[allow(clippy::too_many_arguments)]
    fn rename(&self, req: &Request, parent: INodeNo, name: &OsStr, newparent: INodeNo, newname: &OsStr, flags: RenameFlags, _owner: Option<Owner>, reply: ReplyEmpty) {
        let noreplace = flags.contains(RenameFlags::RENAME_NOREPLACE);
        let exchange = flags.contains(RenameFlags::RENAME_EXCHANGE);
        match self.0.rename(parent.0, name, newparent.0, newname, noreplace, exchange, req.pid()) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        }
    }

    fn link(&self, _req: &Request, _ino: INodeNo, _newparent: INodeNo, _newname: &OsStr, reply: ReplyEntry) {
        reply.error(self.0.refuse_link());
    }

    fn open(&self, req: &Request, ino: INodeNo, flags: OpenFlags, _kill: bool, reply: ReplyOpen) {
        let fs = self.0.clone();
        let pid = req.pid();
        // may wait for the unlock: off the session's thread
        off(move || match fs.open(ino.0, flags.0, pid) {
            Ok((fh, keep)) => reply.opened(FileHandle(fh), if keep { FopenFlags::FOPEN_KEEP_CACHE } else { FopenFlags::empty() }),
            Err(e) => reply.error(e),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn read(&self, _req: &Request, _ino: INodeNo, fh: FileHandle, offset: u64, size: u32, _flags: OpenFlags, _lock: Option<LockOwner>, reply: ReplyData) {
        let fs = self.0.clone();
        off(move || match fs.read(fh.0, offset, size) {
            Ok(b) => reply.data(&b),
            Err(e) => reply.error(e),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn write(&self, _req: &Request, _ino: INodeNo, fh: FileHandle, offset: u64, data: &[u8], _wf: WriteFlags, _flags: OpenFlags, _lock: Option<LockOwner>, reply: ReplyWrite) {
        let fs = self.0.clone();
        let data = data.to_vec();
        // a write into the middle of a file not here reads the chunk it lands in
        off(move || match fs.write(fh.0, offset, &data) {
            Ok(n) => reply.written(n),
            Err(e) => reply.error(e),
        });
    }

    fn flush(&self, _req: &Request, _ino: INodeNo, fh: FileHandle, _lock: LockOwner, reply: ReplyEmpty) {
        let fs = self.0.clone();
        off(move || match fs.flush(fh.0) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        });
    }

    fn release(&self, _req: &Request, _ino: INodeNo, fh: FileHandle, _flags: OpenFlags, _lock: Option<LockOwner>, _flush: bool, reply: ReplyEmpty) {
        match self.0.release(fh.0) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        }
    }

    fn fsyncdir(&self, _req: &Request, _ino: INodeNo, _fh: FileHandle, _datasync: bool, reply: ReplyEmpty) {
        let fs = self.0.clone();
        off(move || match fs.fsyncdir() {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        });
    }

    fn fsync(&self, _req: &Request, _ino: INodeNo, fh: FileHandle, _datasync: bool, reply: ReplyEmpty) {
        let fs = self.0.clone();
        off(move || match fs.fsync(fh.0) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        });
    }

    fn readdir(&self, _req: &Request, ino: INodeNo, _fh: FileHandle, offset: u64, mut reply: ReplyDirectory) {
        match self.0.readdir(ino.0) {
            Ok(entries) => {
                for (i, (ino, kind, name)) in entries.into_iter().enumerate().skip(offset as usize) {
                    if reply.add(INodeNo(ino), i as u64 + 1, kind, name) {
                        break;
                    }
                }
                reply.ok();
            }
            Err(e) => reply.error(e),
        }
    }

    fn statfs(&self, _req: &Request, _ino: INodeNo, reply: ReplyStatfs) {
        // the room left where the drive keeps its chunks
        let (free, total) = commonty_storage::boxes::disk_space(self.0.kept_dir()).unwrap_or((0, 0));
        let b = 4096;
        reply.statfs(total / b, free / b, free / b, 0, 0, b as u32, 255, b as u32);
    }

    #[allow(clippy::too_many_arguments)]
    fn setxattr(&self, _req: &Request, ino: INodeNo, name: &OsStr, value: &[u8], _flags: XattrFlags, _position: u32, _kill: bool, reply: ReplyEmpty) {
        if name != KEEP {
            return reply.error(Errno::EPERM);
        }
        let fs = self.0.clone();
        let (name, value) = (name.to_os_string(), value.to_vec());
        off(move || match fs.setxattr(ino.0, &name, &value) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        });
    }

    fn getxattr(&self, _req: &Request, ino: INodeNo, name: &OsStr, size: u32, reply: ReplyXattr) {
        xattr(reply, size, self.0.getxattr(ino.0, name));
    }

    fn listxattr(&self, _req: &Request, ino: INodeNo, size: u32, reply: ReplyXattr) {
        xattr(reply, size, self.0.listxattr(ino.0));
    }

    fn removexattr(&self, _req: &Request, ino: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        match self.0.removexattr(ino.0, name) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        }
    }

    fn access(&self, _req: &Request, ino: INodeNo, mask: fuser::AccessFlags, reply: ReplyEmpty) {
        match self.0.access(ino.0, mask.bits()) {
            Ok(()) => reply.ok(),
            Err(e) => reply.error(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn create(&self, req: &Request, parent: INodeNo, name: &OsStr, _mode: Mode, _umask: Mode, flags: OpenFlags, _kill: bool, _owner: Owner, _sc: &[SecurityContext<'_>], reply: ReplyCreate) {
        match self.0.create_open(parent.0, name, flags.0, req.pid()) {
            Ok((a, fh)) => reply.created(&TTL, &a, Generation(0), FileHandle(fh), FopenFlags::empty()),
            Err(e) => reply.error(e),
        }
    }
}

/// The drive mounted at `at` for this user only; the session serves it on
/// its own threads until dropped
pub(crate) fn mount(fs: Arc<Fs>, at: &Path) -> std::io::Result<fuser::BackgroundSession> {
    use fuser::{Config, MountOption, SessionACL};
    let opts = |auto: bool| {
        let mut o = vec![MountOption::FSName("commonty".into()), MountOption::Subtype("commonty".into()), MountOption::NoDev, MountOption::NoSuid, MountOption::RW];
        if auto {
            // a crash leaves no dead mount behind (fusermount3 3.15 and later)
            o.push(MountOption::AutoUnmount);
        }
        let mut c = Config::default();
        c.mount_options = o;
        c.acl = SessionACL::Owner;
        c.n_threads = Some(2);
        c
    };
    match fuser::spawn_mount(Fuse(fs.clone()), at, &opts(true)) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => fuser::spawn_mount(Fuse(fs), at, &opts(false)),
        Err(e) => Err(e),
    }
}

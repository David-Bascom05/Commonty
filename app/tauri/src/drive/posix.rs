//! The few FUSE types the drive's answers speak in (fs.rs): fuser's own on
//! Linux, the same shapes on Android, where no FUSE is mounted and the
//! DocumentsProvider (provider.rs) turns them into the system's errors.
#[cfg(target_os = "linux")]
pub(crate) use fuser::{Errno, FileAttr, FileType, INodeNo};

#[cfg(target_os = "android")]
mod own {
    use std::time::SystemTime;

    /// An errno, as the kernel numbers them (Android's are Linux's)
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Errno(i32);

    impl Errno {
        pub const EPERM: Errno = Errno(1);
        pub const ENOENT: Errno = Errno(2);
        pub const EIO: Errno = Errno(5);
        pub const EBADF: Errno = Errno(9);
        pub const EACCES: Errno = Errno(13);
        pub const EEXIST: Errno = Errno(17);
        pub const ENOTDIR: Errno = Errno(20);
        pub const EISDIR: Errno = Errno(21);
        pub const EINVAL: Errno = Errno(22);
        pub const ENOSPC: Errno = Errno(28);
        pub const EROFS: Errno = Errno(30);
        pub const ENOTEMPTY: Errno = Errno(39);
        pub const NO_XATTR: Errno = Errno(61);

        pub fn code(self) -> i32 {
            self.0
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum FileType {
        Directory,
        RegularFile,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct INodeNo(pub u64);

    // what FUSE reads; on Android nothing does
    #[allow(dead_code)]
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct FileAttr {
        pub ino: INodeNo,
        pub size: u64,
        pub blocks: u64,
        pub atime: SystemTime,
        pub mtime: SystemTime,
        pub ctime: SystemTime,
        pub crtime: SystemTime,
        pub kind: FileType,
        pub perm: u16,
        pub nlink: u32,
        pub uid: u32,
        pub gid: u32,
        pub rdev: u32,
        pub blksize: u32,
        pub flags: u32,
    }
}

#[cfg(target_os = "android")]
pub(crate) use own::{Errno, FileAttr, FileType, INodeNo};

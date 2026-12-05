//! Commonty git on a device (docs/design/git.md): `git-remote-commonty`,
//! which lets stock git clone, fetch and push `commonty://owner/repo`, the
//! signed records a repository is made of, and `commonty-git`, the owner's
//! command for what git has no words for (going public, a description), and
//! `git-lfs-commonty`, stock git-lfs's transfer agent for the large files.

pub mod app;
pub mod area;
pub mod device;
pub mod gitcli;
pub mod gixops;
pub mod helper;
pub mod lfs;
pub mod record;
pub mod repo;

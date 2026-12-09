//! Commonty git on a device (docs/design/git.md): `git-remote-commonty`,
//! which lets stock git clone, fetch and push `commonty://owner/repo`, the
//! signed records a repository is made of, `git-lfs-commonty`, stock
//! git-lfs's transfer agent for the large files, and the app's side of both
//! (`serve`): the commands hold no key and reach the Commonty app
//! (docs/design/agent.md).

pub mod actions;
pub mod app;
pub mod area;
pub mod caches;
pub mod checks;
pub mod collabapp;
pub mod ci;
pub mod device;
pub mod dispatch;
pub mod pulls;
pub mod gitcli;
pub mod gixops;
pub mod helper;
pub mod lfs;
pub mod order;
pub mod notify;
pub mod packages;
pub mod protect;
pub mod record;
pub mod releases;
pub mod repo;
pub mod signed;
pub mod serve;
pub mod talk;

pub mod storage;
pub mod shared;

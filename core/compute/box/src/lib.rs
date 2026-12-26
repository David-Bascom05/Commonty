//! A box's side of remote computers (docs/design/compute.md, Remote
//! computers): what a computer is, the VM that runs it, its two encrypted
//! disks and its network. Every QEMU and qemu-img command is built here from
//! a checked `Computer` and paths the box made itself; nothing a member sends
//! reaches a command line.
//!
//! - One VM per computer (Isolation and abuse). Its root disk comes from the
//!   chosen OS image; /home is a second disk, so a rebuild can replace the
//!   root and keep /home.
//! - Both disks are LUKS-encrypted qcow2 files, opened with a key the box
//!   holds only in memory (a tmpfs file) while the computer runs.
//! - Its network is QEMU's user-mode stack, as CI's jobs: outward only, each
//!   connection a socket of the compute service's user, under the egress
//!   firewall (`commonty_compute_core::egress::nft`); no port is forwarded
//!   in. Its SSH is reached over its owner's private network, a second NIC
//!   whose link the box's network service holds (`attach`).
//! - No display and no console file: the rescue console is a socket the box
//!   relays to the owner's app.
//! - A QMP socket for stop, save now (through the guest agent's freeze) and
//!   resize.

pub mod attach;
pub mod computer;
pub mod games;
pub mod host;
pub mod nbd;
pub mod now;
pub mod order;
pub mod qemu;
pub mod qmp;
pub mod saves;
pub mod seed;

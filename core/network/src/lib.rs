//! Commonty's private networks (docs/design/compute.md, Networking): an IP
//! layer on the transport, one network per member, per organisation and per
//! game server, each with its own addresses. A node is a device, or a
//! computer, site, database or game server on a box; the networks come from
//! the signed records (`records`, `book`), and every packet is checked
//! against them (`rules`). Nodes plug in through an OS interface (`tun`), a
//! VM's virtio-net (`vm`), or the app's own network stack (`userspace`).

pub mod addr;
pub mod book;
#[cfg(unix)]
pub mod boxside;
pub mod dns;
pub mod home;
// the program on a box that looks at its home and connects there
#[cfg(target_os = "linux")]
pub mod homelan;
pub mod kept;
pub mod locked;
pub mod marks;
pub mod net_records;
pub mod netkey;
pub mod out;
pub mod packet;
pub mod records;
pub mod router;
pub mod rules;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod tun;
pub mod userspace;
// a VM's link on a box: Linux only (SCM_RIGHTS with MSG_CMSG_CLOEXEC)
#[cfg(target_os = "linux")]
pub mod vm;

pub use router::{follow_records, only_network, Either, NetTrust, Port, Router, Wake, ALPN, NET_ONLY};

/// Where a box's storage service writes the node key the networks route it
/// by, hex, for the control agent to name when it asks the controller for
/// its placements (readable by the storage group)
pub const NODE_FILE: &str = "/run/commonty-network/node";

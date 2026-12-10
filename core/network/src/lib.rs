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
pub mod kept;
pub mod packet;
pub mod records;
pub mod router;
pub mod rules;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod tun;
pub mod userspace;
#[cfg(unix)]
pub mod vm;

pub use router::{only_network, NetTrust, Port, Router, ALPN, NET_ONLY};

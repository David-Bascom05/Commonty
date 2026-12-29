//! Internet through home (docs/design/network-way-out.md): a box as the way
//! out for its owner's devices. Not switched on anywhere yet.

#[cfg(target_os = "linux")]
pub mod closed;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod device;
pub mod frames;
pub mod link;
pub mod share;
#[cfg(target_os = "linux")]
pub mod signin;
pub mod way;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The device's addresses on the way, the same for every device: each has a
/// way of its own, and no address but these comes out of it or goes in.
pub const DEVICE: way::Ends = way::Ends { v4: Ipv4Addr::new(198, 18, 0, 2), v6: Ipv6Addr::new(0xfd63, 0x6f6d, 0x6d6f, 0x6e, 0, 0, 0, 2) };
/// Where the device asks for names: the box asks its own servers
pub const NAMES: [IpAddr; 2] = [IpAddr::V4(Ipv4Addr::new(198, 18, 0, 1)), IpAddr::V6(Ipv6Addr::new(0xfd63, 0x6f6d, 0x6d6f, 0x6e, 0, 0, 0, 1))];
/// The protocol an owner's device asks and switches a box on with: one JSON
/// `Ask` a stream, one line back. Never a network key's.
pub const SAY: &[u8] = b"commonty/way-out-say/1";
/// devices a box carries at once
pub const MOST_DEVICES: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Ask {
    State,
    /// lets the owner's devices use the box's internet, or no longer
    Allow { on: bool },
}

/// What a box says of it
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct State {
    pub on: bool,
    /// devices using it now
    pub devices: usize,
    /// bytes it carried today (UTC), both ways, since the box last started
    pub today: u64,
}

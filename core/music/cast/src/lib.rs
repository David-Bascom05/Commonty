//! Casting Music to UPnP and Sonos renderers (music.md, Casting and
//! speakers). Everything here is text in and text out, with no I/O and no
//! XML library: the few tags that matter are read by a bounded scanner. A
//! renderer proves nothing about itself, so nothing it says is believed
//! beyond what it must be: its answers come from its own address on this
//! network, its control address is on that same host, and what it says of
//! itself is only shown, never run.
pub mod didl;
pub mod found;
pub mod session;
pub mod soap;
mod xml;

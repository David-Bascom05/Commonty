//! The private networks while Commonty is locked (docs/design/
//! network-locked.md): what the unlocked app decides about its network key
//! (`mine`), and the service that carries the networks by that key (`service`).
pub mod mine;
pub mod service;

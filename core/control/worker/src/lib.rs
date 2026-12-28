//! The control Worker (docs/design/control-plane.md): one Durable Object per
//! fleet that places services and public CI jobs on boxes, and keeps the
//! registry of members' boxes. `glue` is the Cloudflare part, built only for
//! wasm32; everything else is tested natively.
#[cfg(all(target_arch = "wasm32", not(feature = "library")))]
mod glue;
pub mod wire;

pub mod contracts;
pub mod cost;
pub mod protocol;
pub mod releases;
pub mod scheduler;

pub mod admin;
pub mod authority;
pub mod boxowner;
pub mod compute;
pub mod deployment;
pub mod domains;
pub mod doors;
pub mod durable;
pub mod engine;
pub mod enrollment;
pub mod fallback;
pub mod entitlement;
pub mod fleet;
pub mod games;
pub mod jobs;
pub mod names;
pub mod network;
pub mod oidc;
pub mod owner;
pub mod pace;
pub mod ownership;
pub mod quota;
pub mod receiver;
pub mod resources;
pub mod ticket;
pub mod tunnel;

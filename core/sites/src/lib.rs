//! Sites (docs/design/compute.md, Sites), static ones so far. A push is built
//! by a CI job ([`build`], from what [`detect`] finds); the member's device
//! checks and packs what the job made ([`pack`]) and signs it as a deployment;
//! which deployment is live is one small signed record ([`record`]), so a
//! switch or a rollback is one write; a box serves it ([`serve`]).
//! Two parts can be replaced: who answers visitors ([`host`]) and how they
//! get there ([`way`]).
//!
//! Not here yet: running a site's server. One is found, built and signed, and
//! no box starts it.

pub mod build;
pub mod bundle;
pub mod checks;
pub mod detect;
pub mod host;
pub mod limits;
pub mod pack;
pub mod pass;
pub mod preview;
pub mod record;
pub mod rules;
pub mod serve;
pub mod way;

pub use commonty_compute_core::sites as names;

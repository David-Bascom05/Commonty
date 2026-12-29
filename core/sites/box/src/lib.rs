//! Members' sites on boxes (docs/design/sites.md, On a box). A member's device
//! puts a site's records and files in the member's own space on each box that
//! holds it ([`given`]); the box's program serves them from there ([`shown`])
//! and tells the front door which boxes hold which site.

pub mod asked;
pub mod awake;
#[cfg(target_os = "linux")]
pub mod channel;
pub mod checks;
pub mod forward;
pub mod given;
pub mod shown;
#[cfg(target_os = "linux")]
pub mod vm;

use commonty_site_names::Word;
use sha2::{Digest, Sha256};

/// A site's id as one of the member's always-on services (copies.rs).
pub fn service(label: &str) -> [u8; 32] {
    Sha256::digest([b"commonty-site-service-v1\0", label.as_bytes()].concat()).into()
}

/// A bundle is kept in parts of this size.
pub(crate) const PART: u64 = 4 << 20;

// In the member's space, under sites/<label>/:
//   placed/<number>       which boxes hold it (copies.rs, Placement)
//   live/<number>-<id>    what is live, signed
//   d/<id>                a deployment, signed
//   b/<id>/<n>            its bundle's parts
//   names/<number>        a domain of the member's own, as the controller
//                         signed it
pub(crate) const SITES: &str = "sites/";

pub(crate) fn placed(label: &str, number: u64) -> String {
    format!("{SITES}{label}/placed/{number:020}")
}

pub(crate) fn named(label: &str, w: &Word) -> String {
    format!("{SITES}{label}/names/{:020}", w.number)
}

pub(crate) fn live(label: &str, number: u64, id: &str) -> String {
    format!("{SITES}{label}/live/{number:020}-{id}")
}

pub(crate) fn deployment(label: &str, id: &str) -> String {
    format!("{SITES}{label}/d/{id}")
}

pub(crate) fn part(label: &str, id: &str, n: u64) -> String {
    format!("{SITES}{label}/b/{id}/{n}")
}

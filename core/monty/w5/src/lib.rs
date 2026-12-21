//! Monty's side of Files, Photos and Movies (docs/design/monty.md, W5).
//!
//! `standin` holds the doc's registration types until W2's crate
//! (`commonty-monty-api`) lands; then `standin` becomes a re-export of it,
//! each service's module moves beside its client as `monty.rs`, and this
//! crate goes away. Nothing outside `standin` knows the difference.
pub mod standin;
pub mod files;
pub mod photos;
pub mod movies;

/// Every manifest this crate publishes, as the contract tests and the
/// debug command see them
pub fn manifests() -> Vec<standin::Manifest> {
    vec![files::manifest(), photos::manifest(), movies::manifest()]
}

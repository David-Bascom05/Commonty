//! What an app tells Monty (docs/design/monty.md, Registration).
//!
//! An app implements this crate and nothing else to become known to Monty:
//! one [`Manifest`] written in code at build time, the [`AppState`] its
//! screens share when asked, and an [`IndexProvider`] for the member's things.
//! No model, no network and no storage live here. The validators in
//! [`validate`] and the sanitising of state in [`state`] are the promises the
//! rest of Monty relies on; every app runs [`contract::check`] in its own
//! tests.

pub mod contract;
pub mod fixtures;
pub mod id;
pub mod manifest;
pub mod state;
pub mod validate;

pub use id::Id;
pub use manifest::{
    Action, Control, Effect, Manifest, Param, ParamType, Place, Routine, Step, WaitEvent,
};
pub use state::{AppState, Field, IndexItem, IndexProvider, ItemRef, Origin, Share, StateSchema};
pub use validate::{validate, Problem};

/// Limits every app is held to. Fleet settings override them at run time; the
/// defaults are the numbers in the design page.
pub mod limits {
    pub const SUMMARY_BYTES: usize = 600;
    pub const FIELD_VALUE_BYTES: usize = 300;
    pub const SELECTION_ITEMS: usize = 20;
    pub const VISIBLE_ITEMS: usize = 20;
    pub const FIELDS: usize = 20;
    pub const TITLE_BYTES: usize = 120;
    pub const DESCRIPTION_BYTES: usize = 300;
    pub const TEXT_PARAM_MAX: usize = 2000;
    pub const ROUTINE_STEPS: usize = 64;
}

//! What an app publishes to Monty (docs/design/monty.md, Registration).
//!
//! The small crate every app implements: [`Manifest`] (places, controls,
//! actions, routines, the state schema and the index it offers), the shapes
//! of [`AppState`] and [`IndexItem`], the validators, a [`mock::MockApp`] and
//! the [`kit`] each app runs as its contract test.
//!
//! No model and no network are in here, and nothing here runs a decision:
//! the types are the promise W1 (core), W3 (the model), W4 (docs) and W5 to
//! W9 (the services) build against. Changing a type is changing a promise:
//! it is done by this crate's own workstream, in a pull request that names
//! the dependents (ci.md).

pub mod debug;
pub mod fixtures;
pub mod ids;
pub mod index;
pub mod kit;
pub mod limits;
pub mod manifest;
pub mod mock;
pub mod phrasings;
pub mod problem;
pub mod registry;
pub mod requests;
pub mod rows;
pub mod shortlist;
pub mod state;
pub mod store;
pub mod validate;

pub use index::{IndexItem, IndexProvider, IndexSpec};
pub use limits::Limits;
pub use manifest::{
    Action, Button, Control, Effect, Manifest, Param, ParamType, Place, Routine, ScreenRoute, Step,
    WaitEvent,
};
pub use problem::{Code, Problem};
pub use registry::{Available, Registry, SpaceView};
pub use requests::RequestSet;
pub use state::{AppState, Audience, Field, FieldSpec, ItemRef, Origin, Share, StateSchema};
pub use validate::validate_manifest;

/// An app: what the shell asks of it. Implemented by each service (in its own
/// `monty.rs`) and by [`mock::MockApp`].
pub trait MontyApp {
    /// Built in code at build time; the same value every call.
    fn manifest(&self) -> Manifest;
    /// The structured description of the screen, asked when the member sends a
    /// message or opens the panel, never on a timer. `None`: nothing to share
    /// (Passwords, lock screens, an app that has no state).
    fn state(&self) -> Option<AppState>;
    /// The member's things, if the app offers an index.
    fn index(&self) -> Option<&dyn IndexProvider>;
}

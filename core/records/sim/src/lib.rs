//! Devices and boxes using a records store, deterministically: one seed makes
//! one script of steps, a script runs one way, and a failing script is cut
//! down to a short one. The shapes (`Rng`, `shrink`, a script and its story)
//! follow `core/storage/sim`, so this can move into its world when that lands.
pub mod io;
pub mod model;
pub mod rng;
pub mod script;
pub mod shrink;
pub mod world;

pub use script::{generate, Config, Script, Step};
pub use world::{run, Outcome, World};

//! Records on Commonty storage (docs/design/records.md, Boxes).
//!
//! [`envelope`]: what a box holds, signed so a box can check it without any
//! key. [`chain`]: who may write, as a signed chain the boxes order.
//! [`seal`]: the store's keys. [`journal`]: the device's file. [`store`]: a
//! store opened, synced and read. [`app`]: what an app uses.
//! [`home`]: one store lent to every app of a device.
pub mod app;
pub mod chain;
pub mod envelope;
pub mod files;
pub mod home;
#[cfg(feature = "testing")]
pub mod full;
mod journal;
mod pages;
pub mod rejoin;
pub mod seal;
pub mod store;
mod syncing;

pub use store::{Accepts, Error, Standing, Store, Withheld};

/// The top of every name a records store keeps in an owner's space
pub const DIR: &str = "records";

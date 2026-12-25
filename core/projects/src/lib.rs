//! Commonty Projects (docs/design/projects.md): planning and tracking work
//! for any team, merged and judged on members' devices. No box, relay or
//! Worker reads an issue.
//!
//! - `store`: the engine-neutral store, its merge rule and role judging
//! - `model`: what a team holds
//! - `numbers`: issue numbers from signed blocks, given offline
//! - `rules`: cycles, rollover, archiving and recurring issues
//! - `filter`, `search`: the filter language and the word index
//! - `views`: lists, groups and boards
//! - `workspace`: a person's teams on one device, and the window's actions
//! - `links`, `words`: links to Git, Pages, Files and Photos, and the words
//!   that make them
//! - `notify`, `inbox`: notifications made on the device, the person's own
//!   file, and the window's actions for them and for links
//! - `local`: in-memory stand-ins until the store is on Pages' crates
//! - `schedule`: the Gantt chart's dates, computed (the extras from here on)
//! - `reports`, `workload`: charts and tables as data
//! - `csv`, `import`, `zip`: reading other trackers' files, writing exports
pub mod csv;
pub mod date;
pub mod fields;
pub mod filter;
pub mod inbox;
pub mod links;
pub mod notify;
pub mod words;
pub mod import;
pub mod local;
pub mod model;
pub mod numbers;
pub mod order;
pub mod reports;
pub mod rules;
pub mod schedule;
pub mod search;
pub mod store;
pub mod testing;
mod undo;
pub mod views;
pub mod workload;
pub mod workspace;
pub mod zip;

pub use store::{Access, Change, Entity, Key, Team};
pub use workspace::Workspace;

/// A person's Projects kept in memory on this device, with blocks it gives
/// itself: what the screens use until the store is on Pages' engine
pub fn in_memory(me: &str, name: &str, device: &str, ids: Box<dyn FnMut() -> String + Send>) -> Workspace {
    let access = local::LocalAccess::with(vec![(store::Person { account: me.into(), name: name.into(), kind: model::Kind::Person }, model::Rung::Owner)]);
    access.add_device(me, device);
    in_memory_with(me, device, access, ids)
}

pub fn in_memory_with(me: &str, device: &str, access: std::sync::Arc<dyn Access>, ids: Box<dyn FnMut() -> String + Send>) -> Workspace {
    let counter = std::sync::Arc::new(local::LocalCounter::default());
    let mut w = Workspace::new(me, device, access, std::sync::Arc::new(local::LocalBlocks), ids);
    let dev = device.to_string();
    w.give_block = Box::new(move |team, _| Some(counter.give(team, &dev)));
    w
}

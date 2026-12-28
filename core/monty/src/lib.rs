//! Monty's core (docs/design/monty.md). Pure Rust, no network, no model of
//! its own: it asks the runtime and the router for jobs.
pub mod actions;
pub mod adapt;
pub mod backend;
pub mod chat;
pub mod codes;
pub mod decide;
pub mod decision;
pub mod extras;
pub mod connectors;
pub mod corrections;
pub mod debug;
pub mod face;
pub mod grammar;
pub mod handoff;
pub mod margin;
pub mod memory;
pub mod memory_pass;
pub mod org;
pub mod persist;
pub mod persona;
pub mod prompt;
pub mod route;
pub mod session;
pub mod short;
pub mod routines;
pub mod types;

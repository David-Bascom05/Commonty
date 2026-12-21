//! Monty's core (docs/design/monty.md). Pure Rust, no network, no model of
//! its own: it asks the runtime and the router for jobs.
pub mod actions;
pub mod backend;
pub mod chat;
pub mod codes;
pub mod decide;
pub mod decision;
pub mod extras;
pub mod grammar;
pub mod handoff;
pub mod margin;
pub mod persona;
pub mod prompt;
pub mod route;
pub mod routines;
pub mod types;

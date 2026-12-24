//! The Commonty app's logic, apart from any window or system: which release
//! to take, when to lock, what the window may ask for, the spam filter, and the audit that
//! holds the window's configuration to docs/design/app.md
pub mod agent;
pub mod apps;
pub mod audit;
pub mod commands;
pub mod crash;
pub mod files;
pub mod git;
pub mod lock;
pub mod message;
pub mod org;
pub mod pages;
pub mod pages_boxes;
pub mod pages_md;
pub mod pages_pdf;
pub mod release;
pub mod recovery_schedule;
pub mod settings;
pub mod spam;
pub mod sync;
pub mod update;

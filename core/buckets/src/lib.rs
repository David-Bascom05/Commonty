//! Buckets (docs/design/buckets.md): S3 over a store of objects. Every
//! request is signed with a limited key and checked
//! (`commonty_accounts_limited::check`) before the store is touched: the
//! store's operations in [`service`] take the check's `Permit`.
//!
//! Not here yet: the store over Files (only [`store::Memory`]), the app's
//! and a box's wiring, and streaming bodies.

pub mod http;
pub mod md5;
pub mod s3;
pub mod service;
pub mod sigv4;
pub mod store;
pub mod xml;

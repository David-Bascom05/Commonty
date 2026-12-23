//! Buckets (docs/design/buckets.md): S3 over a store of objects. Every
//! request is signed with a limited key and checked
//! (`commonty_accounts_limited::check`) before the store is touched: the
//! store's operations in [`service`] take the check's `Permit`.
//!
//! [`public`] is what a box serves of a public bucket: no key, only a signed
//! list.
//!
//! Not here yet: the store over Files (only [`store::Memory`]) and the app's
//! and a box's wiring.

pub mod asking;
pub mod client;
pub mod disk;
pub mod http;
pub mod kept;
pub mod local;
pub mod md5;
pub mod public;
pub mod s3;
pub mod service;
pub mod sigv4;
pub mod store;
pub mod xml;

//! The names Worker (docs/design/accounts.md, Names): one Durable Object holds
//! the names log and applies `commonty-accounts-core` to each signed request,
//! one at a time. `service` is the whole logic and runs anywhere; `glue` is
//! the Cloudflare part, built only for wasm32.

#![forbid(unsafe_code)]

pub mod service;
pub mod wire;

#[cfg(target_arch = "wasm32")]
mod glue;

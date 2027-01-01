//! Commonty storage over the network (docs/design/storage.md, Repair): a
//! box serves its piece store to signed requests, straight on a shared
//! network or through a relay it dials out to; the owner's devices and other
//! boxes reach it as a remote PieceStore; the storage Worker grants repair
//! leases and spot-checks boxes.

pub mod ai;
pub mod allowance;
pub mod arbiter;
pub mod backoff;
pub mod bare;
pub mod book_asks;
pub mod closed;
pub mod compute_now;
pub mod game;
#[cfg(target_os = "linux")]
pub mod home;
#[cfg(target_os = "linux")]
pub mod way_out;
pub mod home_list;
pub mod config;
pub mod copies;
#[cfg(unix)]
pub mod convert;
pub mod disks;
pub mod feed;
pub mod film;
pub mod link;
pub mod listed;
pub mod relay_budget;
pub mod relay_check;
pub mod relay_gate;
pub mod mine;
pub mod network;
pub mod noise;
pub mod observe;
pub mod people;
pub mod public;
pub mod public_fetch;
pub mod reach;
pub mod replica;
pub mod front;
pub mod removed;
pub mod roots;
pub mod remote;
pub mod records;
pub mod resource;
pub mod server;
pub mod shared;
pub mod service;
pub mod status;
pub mod tpm;
mod turns;
pub mod tv;
pub mod tv_give;
pub mod tv_watch;
pub mod wire;

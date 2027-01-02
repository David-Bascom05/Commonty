//! The app's device (docs/design/app.md): its key store, signing in, the
//! storage client while unlocked, the lock, the settings, the boxes and the
//! live change feed. Every service of the app (commonty-app-photos, -movies,
//! -mail, -git, -computers, -org, -updater) is built on it and adds to it
//! through an extension trait; the device names none of them (hooks.rs)
pub mod account;
/// The kind of an error when nobody answered
pub use commonty_accounts::away;
mod again;
pub mod accountkey;
pub mod adding;
pub mod allowance;
#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "ios")]
pub mod ios;
/// The phone this is: what both kinds are asked by the same name
#[cfg(target_os = "android")]
pub use android as phone;
#[cfg(target_os = "ios")]
pub use ios as phone;
pub mod apps;
pub mod ask_pace;
pub mod box_keys;
pub mod boxes;
pub mod buckets;
pub mod control;
pub mod crash;
pub mod device;
pub mod devkey;
#[cfg(target_os = "linux")]
pub mod desktop_env;
pub mod emoji;
pub mod feed;
pub mod downloads;
pub mod files;
pub mod files_open;
pub mod given;
pub mod guest_words;
pub mod here;
pub mod hooks;
#[cfg(not(target_os = "android"))]
pub mod instance;
pub mod invites;
pub mod kept;
pub mod net;
pub mod notes;
pub mod notify;
pub mod on_tv;
pub mod online;
pub mod openfiles;
pub mod ownership;
pub mod plans;
pub mod played;
pub mod presses;
pub mod privnet;
pub mod reads;
pub mod recovery_test;
pub mod saves;
pub(crate) mod second;
pub mod send;
pub mod shared;
pub mod shelf;
pub mod signin;
pub mod sitting;
pub mod trust;
mod tv_lock;
pub mod tv_page;
pub mod tvs;
pub mod uploads;
mod uploads_folder;
mod uploads_list;

// what the end-to-end tests of the device and its services share
#[cfg(all(any(test, feature = "testing"), unix))]
pub mod testing;
#[cfg(any(test, feature = "testing"))]
pub mod thread_cpu;
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
// the example of docs/design/layers.md, which names this crate as an app does
#[cfg(test)]
extern crate self as commonty_app_device;
#[cfg(all(test, unix))]
mod example_app;
#[cfg(all(test, unix))]
mod e2e_no_answer;
#[cfg(all(test, unix))]
mod e2e_no_wait;
#[cfg(all(test, unix))]
mod careless;
#[cfg(test)]
mod e2e_no_lock;
#[cfg(all(test, unix))]
mod e2e_adding;
#[cfg(all(test, unix))]
mod e2e_back;
#[cfg(all(test, unix))]
mod e2e_take;
#[cfg(all(test, unix))]
mod e2e_recovery;
#[cfg(all(test, unix))]
mod e2e_close;
#[cfg(all(test, unix))]
mod e2e_homes;
#[cfg(all(test, unix))]
mod e2e_mailkey;
#[cfg(all(test, unix))]
mod e2e_unlock;
#[cfg(all(test, unix))]
mod e2e_upgrade;

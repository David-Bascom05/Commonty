//! The app's Git (docs/design/git.md): the member's repositories mirrored
//! from storage and read for the window; `gitworld` makes a world of them
//! for the walk and the tests
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e_git;
#[cfg(all(test, unix))]
mod e2e_first;
#[cfg(all(test, unix))]
mod e2e_keys;
#[cfg(all(test, unix))]
mod e2e_queue;
#[cfg(all(test, unix))]
mod e2e_restore;
#[cfg(all(test, unix))]
mod e2e_shared;
pub mod beside;
pub mod ci;
#[cfg(all(test, unix))]
mod e2e_no_wait;
pub mod git;
pub mod keys;
pub mod gitworld;
pub mod local;
pub mod shared;
mod tell;

use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use prelude::*;

/// What this crate adds to the device
pub mod prelude {
    pub use crate::beside::GitStorage;
    pub use crate::ci::CiExt;
    pub use crate::git::GitExt;
    pub use crate::shared::SharedGitExt;
}

struct Git;

impl Service for Git {
    // the way to the users Worker, with this device's key, then the cards of
    // the repositories opened, and which there are
    fn forget(&self, _: &Device, ended: u64) {
        commonty_git::order::forget(ended);
        commonty_git::app::forget_all(ended);
    }
    fn held(&self, device: &Device) -> u64 {
        git::held(device)
    }
    fn users_ready(&self, device: &Device) {
        // who owns a check's runner: the controller says, signed, when asked
        // (branch protection's "a machine the author doesn't own")
        device.ask_runner_owners();
        device.order_git();
    }
    fn after_sync(&self, device: &Device) {
        tell::news(device, false);
    }
    fn synced(&self, device: &Device, services: &std::collections::BTreeSet<&'static str>) {
        if services.contains("git") {
            tell::news(device, true);
        }
    }
    // a repository is read when its page looks again: only the bell looks now
    fn shared_changed(&self, device: &Device, ns: &commonty_accounts_worker::content::Namespace) -> Option<Result<(), String>> {
        if ns.service == "git" {
            tell::news(device, true);
        }
        None
    }
}

/// Git, told what the device does (commonty_app_device::hooks)
pub fn register() {
    // without the users service's word nothing is written in the clear
    commonty_git::order::expect();
    hooks::register("git", &Git);
}

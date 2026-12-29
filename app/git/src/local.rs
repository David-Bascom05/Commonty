//! The member's repositories on this device, as `commonty_git::app` reads
//! them
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_git::app::{Handed, Local, Pieces};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::git::Counter;

/// The git site (fleet.json `gitUrl`)
pub fn site() -> String {
    let fleet: Value = commonty_app_device::signin::fleet();
    // a test is given none: a name nothing answers at
    fleet["gitUrl"].as_str().unwrap_or(if commonty_app_device::signin::refused() { "https://git.invalid" } else { "https://git.commonty.org" }).trim_end_matches('/').to_string()
}

/// The library for one member's repositories in `dir`, for the sitting the
/// device is in: it holds nothing in memory past it
pub fn local(device: &Device, dir: &Path, username: &str) -> Local {
    let sitting = device.this_sitting();
    let mut l = Local::new(dir, username).with_site(&site()).within(move || sitting.as_ref()?.stands()).with_pieces(pieces(device)).with_shapes(shapes(device));
    // the names counter's key: pull requests are read with it, by the CI
    // pass too (pulls.rs)
    l.names_key = device.cfg.names_key;
    named(device, l)
}

/// `local`, knowing the members by the names log, read when first asked
pub fn named(device: &Device, local: Local) -> Local {
    match device.users() {
        Ok(users) => local.with_names(crate::git::NamesLog::of(users)),
        Err(_) => local,
    }
}

/// `local`, with which a new issue or pull request takes its number as the
/// window's does, where the users service is there to ask
pub fn counted(device: &Device, local: Local) -> Local {
    let (Ok(users), Ok(account)) = (device.users(), device.account_key()) else { return local };
    let Ok(key) = device.by("git").with_client_mut(|c| Ok(c.device_key())) else { return local };
    let names_key = local.names_key;
    local.with_counter(std::sync::Arc::new(Counter { users, account, device: key }), names_key)
}

// The file a viewer is being handed in pieces, until nobody asks on
#[derive(Default)]
struct Handing {
    file: Option<(Handed, Instant)>,
    watched: bool,
}
impl OfSitting for Handing {
    const APP: &'static str = "git";
}
const IDLE: Duration = Duration::from_secs(10);

struct InSitting(Device, Option<Sitting>);
impl Pieces for InSitting {
    fn held(&self) -> Option<Handed> {
        self.1.as_ref()?.memory(|h: &mut Handing| h.file.as_ref().map(|(f, _)| f.clone()))?
    }

    fn hold(&self, file: Option<Handed>) {
        let Some(s) = &self.1 else { return };
        let watch = s.memory(|h: &mut Handing| {
            h.file = file.map(|f| (f, Instant::now()));
            h.file.is_some() && !std::mem::replace(&mut h.watched, true)
        });
        if watch == Some(true) {
            self.0.behind("git", |s| {
                while s.memory(|h: &mut Handing| {
                    h.file.take_if(|(_, asked)| asked.elapsed() >= IDLE);
                    h.watched = h.file.is_some();
                    h.watched
                }) == Some(true)
                {
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
        }
    }
}

/// Where a file handed over in pieces is held between them: in the device's
/// memory for this sitting
pub fn pieces(device: &Device) -> std::sync::Arc<dyn Pieces> {
    std::sync::Arc::new(InSitting(device.clone(), device.this_sitting()))
}

/// What draws a file's shapes for this sitting: ended by a lock
pub fn shapes(device: &Device) -> impl Fn(&str, Vec<u8>, commonty_git::app::Beside) -> Result<Vec<u8>, String> + Send + Sync + 'static {
    let sitting = device.this_sitting();
    move |path, file, beside| commonty_shapes::shapes(path, file, beside, || sitting.as_ref().is_some_and(|s| s.now()))
}

#[cfg(test)]
mod tests {
    // the running app's device is built from the fleet's settings, and what it
    // reads repositories with carries the names counter's key: without it no
    // pull request's opening counts
    // the device stand-in is Unix-only (commonty_app_device::testing)
    #[cfg(unix)]
    #[test]
    fn the_running_apps_repositories_are_read_with_the_names_key() {
        let tmp = tempfile::tempdir().unwrap();
        let device = commonty_app_device::testing::again(tmp.path());
        let named = commonty_app_device::signin::Config::from_fleet().names_key;
        assert!(named.is_some(), "fleet.json names the counter's key");
        assert_eq!(super::local(&device, &tmp.path().join("git"), "ann").names_key, named);
    }

    // A file handed over in pieces is held for its sitting only, and no longer
    // than somebody asks on for it
    #[cfg(unix)]
    #[test]
    fn a_file_in_pieces_is_not_held_past_a_lock() {
        use super::*;
        use commonty_app_device::testing::{alone, PIN};
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        let file = || Some(Handed::read("large", || Ok(vec![7; 9])).unwrap());
        // never unlocked
        pieces(&d).hold(file());
        assert!(pieces(&d).held().is_none());
        d.unlock(Some(PIN)).unwrap();
        let one = pieces(&d);
        one.hold(file());
        assert!(one.held().is_some() && pieces(&d).held().is_some(), "held for the next piece");
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(one.held().is_none());
        // and what the ended sitting still asks is not kept, nor given to the next
        one.hold(file());
        d.unlock(Some(PIN)).unwrap();
        let two = pieces(&d);
        assert!(one.held().is_none() && two.held().is_none());
        // nobody asks on
        two.hold(file());
        let s = d.this_sitting().unwrap();
        s.memory(|h: &mut Handing| h.file.as_mut().unwrap().1 = Instant::now().checked_sub(IDLE).unwrap());
        let began = Instant::now();
        while two.held().is_some() {
            assert!(began.elapsed() < Duration::from_secs(9), "still held");
            std::thread::sleep(Duration::from_millis(5));
        }
        // and the next one is watched again
        two.hold(file());
        assert_eq!(s.memory(|h: &mut Handing| h.watched), Some(true));
    }
}

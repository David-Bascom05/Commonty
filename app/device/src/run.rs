//! The app's loops: what keeps a device in step with no one asking. The
//! changes the boxes signal taken in, what was saved sent up, a sync when one
//! is due, the idle lock, and the services' periodic passes. The app starts
//! them (`start`) with its window as the `Shell`; the two-devices test
//! (tests/devices) starts the same ones with no window.

use crate::device::{now, Device};
use crate::feed::Pending;
use std::sync::Arc;
use std::time::Duration;

/// How often the services' periodic passes run (hooks.rs: Photos' backups)
pub const PERIODIC: Duration = Duration::from_secs(300);
/// How often the tick loop looks: idle lock, uploads, a sync when due
pub const TICK: Duration = Duration::from_secs(15);

/// What the loops need of whatever runs them. Everything but the device has
/// a default that does nothing
pub trait Shell: Send + Sync + 'static {
    fn device(&self) -> &Device;
    /// The window told what a signal changed
    fn feed(&self, _p: &Pending) {}
    /// A signal's changes are taken in
    fn signalled(&self, _p: &Pending) {}
    /// Mail may have come
    fn new_mail(&self) {}
    /// Services whose files changed, for the screens that show them
    fn changed(&self, _services: &[&'static str]) {}
    /// Whether the services' periodic passes run (not in the window's tests)
    fn periodic(&self) -> bool {
        true
    }
    /// The account's state, known only after the unlock answered
    fn account(&self) {}
    /// First thing every tick, then after its sync, then last, for what
    /// only the app's window does
    fn ticking(&self) {}
    fn ticked(&self) {}
    fn tick_done(&self, _synced: bool, _changed: &[&'static str]) {}
    fn online(&self, _offline: bool) {}
    /// Ending: the loops take no more work
    fn stopping(&self) -> bool {
        false
    }
}

/// Start the loops. Once, before or after the device is unlocked: each does
/// nothing while it is locked
pub fn start(shell: Arc<dyn Shell>) {
    if shell.periodic() {
        let shell = shell.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(PERIODIC);
            if shell.stopping() {
                return;
            }
            crate::hooks::periodic(shell.device());
        });
    }
    let signals = shell.clone();
    std::thread::spawn(move || follow_signals(signals.as_ref()));
    std::thread::spawn(move || tick(shell));
}

/// The longest an unlock waits for the users service to say this device is
/// still the account's (it answers in well under 100 ms when it is there)
const STANDING_WAIT: Duration = Duration::from_millis(1500);

/// The person unlocks: whether this device is still the account's, answered
/// in time (a removed device never shows Home; a slow answer does not hold
/// Home up, and locks the app when it comes, if it says removed), then
/// behind Home the boxes, and the uploads on their own
pub fn unlock(shell: &Arc<dyn Shell>, pin: Option<&str>) -> Result<(), String> {
    let asker = shell.clone();
    let standing = move |key: Arc<dyn commonty_storage::keys::DeviceKey>| -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let shell = asker.clone();
        std::thread::spawn(move || {
            let device = shell.device();
            let r = device.check_standing(key.as_ref());
            if tx.send(r.clone()).is_err() {
                if let Err(e) = r {
                    eprintln!("{e}");
                    device.lock(commonty_app_core::lock::Why::Asked);
                }
            }
        });
        rx.recv_timeout(STANDING_WAIT).unwrap_or(Ok(()))
    };
    let before = shell.device().users_answered();
    shell.device().unlock_now(pin, &standing)?;
    // not answered yet: asked again, and the window told once it is
    let s = shell.clone();
    std::thread::spawn(move || {
        let offline = |down| s.online(down);
        if s.device().confirm_standing(before, &std::thread::sleep, &offline) {
            s.account();
        }
    });
    // the boxes, behind Home
    let s = shell.clone();
    std::thread::spawn(move || s.device().after_unlock());
    // uploads on their own, never in the way of reads (Device::upload_loop)
    let s = shell.clone();
    std::thread::spawn(move || s.device().upload_loop());
    Ok(())
}

/// The person quits the app (the tray's Quit), before the process ends
pub fn quit(device: &Device) {
    device.send_before_close(crate::send::BEFORE_CLOSE);
    device.locking.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

// the boxes' signals (feed.rs): what changed synced at once, the window told
fn follow_signals(shell: &dyn Shell) {
    loop {
        let device = shell.device();
        let p = device.feed.wait(Duration::from_secs(3600));
        if shell.stopping() {
            return;
        }
        let early = !p.has(commonty_feed::Topic::Mail) && p.shared.is_empty();
        let told = std::cell::Cell::new(false);
        let taken = || {
            if early && !told.replace(true) {
                shell.feed(&p);
            }
        };
        if device.sync_on_signal(&p, &taken) {
            if p.has(commonty_feed::Topic::Mail) {
                shell.new_mail();
                #[cfg(not(target_os = "android"))]
                if let Err(e) = crate::hooks::take_in_mail(device) {
                    eprintln!("mail not taken in: {e}");
                }
            }
            if !told.get() {
                shell.feed(&p);
            }
            shell.signalled(&p);
            // what the signal's topics did not name (mail's files), and
            // Photos again now its library is read
            let named = p.services();
            let changed: Vec<&'static str> = std::mem::take(&mut *device.changed.lock().unwrap_or_else(|e| e.into_inner()))
                .into_iter()
                .filter(|s| *s == "photos" || !named.contains(s))
                .collect();
            if !changed.is_empty() {
                shell.changed(&changed);
            }
        }
    }
}

fn tick(shell: Arc<dyn Shell>) {
    loop {
        std::thread::sleep(TICK);
        if shell.stopping() {
            return;
        }
        let device = shell.device();
        device.tick();
        shell.ticking();
        if device.with_client(|_| Ok(())).is_ok() && !device.uploading() {
            let s = shell.clone();
            std::thread::spawn(move || s.device().upload_loop());
        }
        let synced = device.sync_if_due(crate::net::network_now());
        shell.ticked();
        if synced {
            shell.new_mail();
        }
        let changed: Vec<&'static str> = std::mem::take(&mut *device.changed.lock().unwrap_or_else(|e| e.into_inner())).into_iter().collect();
        if !changed.is_empty() {
            shell.changed(&changed);
        }
        shell.tick_done(synced, &changed);
        if device.in_front.load(std::sync::atomic::Ordering::SeqCst) && device.online.due(now()) {
            if let Some(offline) = device.check_online() {
                shell.online(offline);
            }
        }
    }
}

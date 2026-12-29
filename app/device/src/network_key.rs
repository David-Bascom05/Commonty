//! The network key as the device drives it (docs/design/network-locked.md):
//! after each sync a turn of `commonty_app_network::drive`, given what this
//! device knows, and the networks' own actions, whoever carries them now
use crate::device::Device;
use commonty_app_network::drive::{Opened, Turn};
use commonty_app_network::Forward;
use commonty_network::locked::service::Mine;
use serde_json::Value;
use std::sync::atomic::Ordering::SeqCst;

/// Kept with the account once the person was told, on whichever device
const TOLD: &str = ".commonty/network-stays-told";

impl Device {
    /// Behind the sync that asks for it, which never waits for a box here
    pub(crate) fn network_key_turn(&self) {
        // a guest's device is on the servers' networks by its own key
        if self.bound().is_none_or(|b| b.guest) {
            return;
        }
        let Some(sitting) = self.sitting() else { return };
        let unlocked = self.privnet.turned.swap(sitting + 1, SeqCst) != sitting + 1;
        let d = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = d.network_key_turned(sitting, unlocked) {
                eprintln!("network key: {e}");
            }
        });
    }

    fn network_key_turned(&self, sitting: u64, unlocked: bool) -> Result<(), String> {
        let keeper = self.privnet.held().ok_or("this device has no private networks")?;
        let view = self.read_copy()?;
        let device = view.device_key();
        let mine = Mine { account: self.account_key()?, device: device.public() };
        let others = view.account().devices().iter().filter(|m| m.sign != mine.device).map(|m| (m.sign, m.name.clone())).collect();
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let named = |k: &commonty_transport::NodeKey| {
            let at = self.with_client(|c| Ok(self.net.box_dial_key(c, &k.0).map(|d| d.0))).ok().flatten();
            commonty_app_network::given::ABox { name: "a box".into(), at: at.unwrap_or_else(|| commonty_transport::NodeAddr::new(*k)) }
        };
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let way = {
            let control = crate::privnet::control_key();
            let signers = crate::privnet::signers(self.cfg.owner, &self.cfg.admins, self.cfg.names_key, control.as_deref()).ok_or("no signers")?;
            let boxes = self.home_boxes()?;
            let boxes = self.with_client(|c| {
                let at = |k: &[u8; 32]| self.net.box_dial_key(c, k).map(|d| d.0);
                Ok(boxes.into_iter().filter_map(|(k, name)| Some(commonty_app_network::given::ABox { name, at: at(&k)? })).collect())
            })?;
            let relays = self.net.nas_relays().ok_or("not connected")?;
            let pinned = relays.pinned.iter().filter_map(|r| commonty_transport::RelaySpec::parse(r)).collect();
            let (transport, rt) = self.net.feed_transport().ok_or("not connected")?;
            commonty_app_network::drive::carrying::Way { signers, boxes, at: &named, relays: relays.urls, pinned, transport, rt }
        };
        self.privnet.drive.turn(&Turn {
            mine,
            by: &|m| device.sign(m),
            keeper: &keeper,
            joins: &self.privnet,
            others,
            lets_known: &|| self.privnet.lets_known(),
            unlocked,
            offer: &|| self.offer_records(),
            still: &|| self.sitting() == Some(sitting),
            #[cfg(any(target_os = "linux", target_os = "android"))]
            way,
        });
        Ok(())
    }

    /// The networks and forwards, the app's and those that stay while locked
    pub fn network_status(&self) -> Value {
        self.privnet.drive.status(&self.privnet, self.net.router().map(|r| r.0).as_ref())
    }

    /// A connection to a port of a name on this device's networks, which ends
    /// at a lock
    pub fn network_connect(&self, name: &str, port: u16) -> Result<Opened, String> {
        let (_, rt, _) = self.net.router().ok_or("not connected to the fleet")?;
        self.privnet.drive.connect(&self.privnet, rt, name, port)
    }

    pub fn network_forward(&self, name: &str, port: u16) -> Result<Forward, String> {
        let keeper = self.privnet.held().ok_or("this device has no private networks")?;
        let me = self.read_copy()?.device_key().public();
        self.privnet.drive.forward(&self.privnet, &keeper, &me, name, port)
    }

    pub fn network_unforward(&self, local: u16) -> Result<(), String> {
        self.privnet.drive.unforward(&self.privnet, local)
    }

    pub fn network_system(&self, on: bool) -> Result<(), String> {
        self.privnet.drive.set_system(&self.privnet, on)?;
        // the service cannot ask for an interface: a turn does
        self.network_key_turn();
        Ok(())
    }

    /// Whether the networks stay on while Commonty is locked
    pub fn network_stays(&self, on: bool) -> Result<(), String> {
        self.privnet.drive.switch(on)?;
        self.network_key_turn();
        Ok(())
    }

    /// The same turned off from the lock screen, where nothing of the account
    /// is open: the service and its key go now, and the others are told once
    /// this device is unlocked
    pub fn network_off(&self) -> Result<(), String> {
        // also before anything else here has read what the switch says
        self.privnet.drive.open(&self.dir);
        self.privnet.drive.switch(false)
    }

    pub(crate) fn read_network_told(&self, client: &commonty_storage::client::Client) {
        let told = match client.resolve(TOLD) {
            Ok(_) => true,
            Err(commonty_storage::Error::NotFound(_)) => false,
            // not known: asked again at the next sync, and nothing is said
            Err(_) => return,
        };
        let mut t = self.privnet.told.lock().unwrap_or_else(|e| e.into_inner());
        *t = Some(told || *t == Some(true));
    }

    pub(crate) fn network_untold(&self) -> bool {
        *self.privnet.told.lock().unwrap_or_else(|e| e.into_inner()) == Some(false)
    }

    /// The person has read it
    pub fn network_told(&self) -> Result<(), String> {
        self.save_file(TOLD, b"1")?;
        *self.privnet.told.lock().unwrap_or_else(|e| e.into_inner()) = Some(true);
        Ok(())
    }

    /// At the app's start: this app may run the service, and brings the
    /// networks back that stayed on before the computer was restarted
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn network_begins(&self, release: &str) {
        commonty_app_network::drive::carrying::allow(release);
        self.privnet.drive.open(&self.dir);
        let d = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = d.privnet.drive.begin() {
                eprintln!("network key: {e}");
            }
        });
    }
}

// on Unix, as the box they use (`testing`)
#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn a_person_is_told_once_on_whichever_device_and_not_before_a_sync_has_looked() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(&tmp.path().join("phone"));
        *d.privnet.told.lock().unwrap() = None;
        assert!(!d.network_untold(), "not known is not \"untold\"");
        assert_eq!(d.sync_whole(), Ok(true));
        assert!(d.network_untold());
        d.network_told().unwrap();
        assert!(!d.network_untold());
        assert_eq!(d.sync_whole(), Ok(true));
        // another device of the same person hears it with its sync
        let mut laptop = crate::testing::second(&d, &tmp.path().join("laptop"), &slow);
        laptop.sync().unwrap();
        assert!(laptop.resolve(super::TOLD).is_ok());
        *d.privnet.told.lock().unwrap() = None;
        assert_eq!(d.sync_whole(), Ok(true));
        assert!(!d.network_untold(), "read back from the account");
    }

    #[test]
    fn turned_off_while_locked_it_is_off_and_nothing_else_answers() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, _slow) = crate::testing::with_slow_box(&tmp.path().join("phone"));
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(d.network_told().is_err() && d.network_forward("db.alice.internal", 5432).is_err());
        d.network_off().unwrap();
        assert!(!d.privnet.drive.shown().on);
    }
}

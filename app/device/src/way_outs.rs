//! Internet through home (docs/design/network-way-out.md), as the window has
//! it: which of the account's boxes let its devices use their internet, asked
//! of each over this device's own key, and whether this device goes through one.

use crate::device::{now, Device};
use crate::homes::asked;
use commonty_network::out::{Ask, State, SAY};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Key = [u8; 32];

const ASK_WAIT: Duration = Duration::from_secs(12);
/// while the page is open
const ASK_EVERY: u64 = 20;

#[derive(Default)]
pub struct WayOuts {
    // what each box said last; one that cannot is not among them
    said: Arc<Mutex<BTreeMap<Key, State>>>,
    tried: Mutex<BTreeMap<Key, u64>>,
    busy: Arc<Mutex<BTreeSet<Key>>>,
}

fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Device {
    // behind the page: never waited for
    fn way_outs_ask(&self, boxes: &[(Key, String)]) {
        for (key, _) in boxes {
            let due = held(&self.way_outs.tried).get(key).copied().unwrap_or(0) + ASK_EVERY <= now();
            if !due {
                continue;
            }
            let Ok(Some((addr, t, rt))) = self.with_client(|c| Ok(self.net.box_dial_key(c, key))) else { continue };
            if !held(&self.way_outs.busy).insert(*key) {
                continue;
            }
            held(&self.way_outs.tried).insert(*key, now());
            let (said, busy, key) = (self.way_outs.said.clone(), self.way_outs.busy.clone(), *key);
            rt.spawn(async move {
                // one that could and is away now is still shown
                if let Ok(s) = asked(t, addr, SAY, &Ask::State, ASK_WAIT).await.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string())) {
                    held(&said).insert(key, s);
                }
                held(&busy).remove(&key);
            });
        }
    }

    /// What the page shows. `offered`: this device can go through a box
    pub fn way_outs_shown(&self) -> Result<Value, String> {
        let boxes = self.home_boxes()?;
        self.way_outs_ask(&boxes);
        let said = held(&self.way_outs.said).clone();
        let shown: Vec<Value> = boxes
            .iter()
            .filter_map(|(k, name)| said.get(k).map(|s| json!({ "key": hex::encode(k), "name": name, "on": s.on, "devices": s.devices, "today": s.today })))
            .collect();
        let now = self.way_out_now().map(|mut w| {
            let name = boxes.iter().find(|(k, _)| w["box"] == hex::encode(k)).map(|(_, n)| n.clone());
            w["name"] = json!(name);
            w
        });
        let up = self.privnet.drive.up();
        Ok(json!({ "offered": cfg!(target_os = "linux") && self.privnet.drive.shown().offered, "up": up, "now": now, "boxes": shown, "asking": !held(&self.way_outs.busy).is_empty() }))
    }

    /// "Let my devices use this box's internet", or no longer
    pub fn way_out_allow(&self, key: &str, on: bool) -> Result<(), String> {
        let key = self.home_box(key)?;
        let (addr, t, rt) = self.with_client(|c| self.net.box_dial_key(c, &key).ok_or_else(|| "not connected to the fleet".to_string()))?;
        let v = crate::net::off_runtime(|| rt.block_on(asked(t, addr, SAY, &Ask::Allow { on }, ASK_WAIT)))?;
        let s: State = serde_json::from_value(v).map_err(|_| "the box said something else".to_string())?;
        held(&self.way_outs.said).insert(key, s);
        Ok(())
    }

    /// All of this device's internet through that box from now on
    pub fn way_out_through(&self, key: &str) -> Result<(), String> {
        let key = self.home_box(key)?;
        #[cfg(target_os = "linux")]
        return self.privnet.drive.way_out(&commonty_transport::NodeKey(key));
        #[cfg(not(target_os = "linux"))]
        {
            let _ = key;
            Err("this device cannot yet".into())
        }
    }

    /// "Use this connection instead". Not while locked: whoever holds the
    /// device could then lead its traffic past home
    pub fn way_out_ends(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        return self.privnet.drive.way_out_ends();
        #[cfg(not(target_os = "linux"))]
        Ok(())
    }

    // the private networks the account's boxes stand in, by the addresses this
    // device reaches them at. A home's network is taken for a /24, as nearly
    // every router makes it
    #[cfg(target_os = "linux")]
    fn home_ranges(&self) -> Result<Vec<String>, String> {
        let mut out = BTreeSet::new();
        for (key, _) in self.home_boxes()? {
            let Some((at, ..)) = self.with_client(|c| Ok(self.net.box_dial_key(c, &key)))? else { continue };
            out.extend(at.direct.iter().filter_map(|a| match a.ip().to_canonical() {
                std::net::IpAddr::V4(v) if v.is_private() => Some(format!("{}.{}.{}.0/24", v.octets()[0], v.octets()[1], v.octets()[2])),
                _ => None,
            }));
        }
        Ok(out.into_iter().collect())
    }

    /// "Sign in to this Wi-Fi": one window goes out by it, and nothing else.
    /// Not while locked
    pub fn way_out_sign_in(&self, on: bool) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            if on {
                let sitting = self.this_sitting().ok_or("locked")?;
                return self.privnet.drive.sign_in(&self.home_ranges()?, move || sitting.now());
            }
            self.privnet.drive.sign_in_ends();
        }
        #[cfg(not(target_os = "linux"))]
        let _ = on;
        Ok(())
    }

    /// While the internet is stopped: whether that window is open. None where
    /// there is none to open
    pub(crate) fn way_out_signing_in(&self) -> Option<bool> {
        #[cfg(target_os = "linux")]
        return Some(self.privnet.drive.signing_in());
        #[cfg(not(target_os = "linux"))]
        None
    }

    pub(crate) fn way_out_now(&self) -> Option<Value> {
        #[cfg(target_os = "linux")]
        return self.privnet.drive.way_out_now();
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// For the window's status, locked or not: whether it is on, and whether
    /// the internet goes. No box's name
    pub(crate) fn way_out_view(&self) -> Option<bool> {
        self.way_out_now().map(|w| w["is"] == "through")
    }
}
